package com.avymic.app

import java.io.IOException
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.SocketAddress
import java.nio.ByteBuffer
import java.security.SecureRandom
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

/** Minimal protocol v2 receiver used to test the client without a desktop. */
class FakeDesktop(
    private val token: ByteArray,
    port: Int = 0,
    private val lostControls: Int = 0,
) : AutoCloseable {
    private val socket = DatagramSocket(null).apply {
        reuseAddress = true
        bind(InetSocketAddress(InetAddress.getByName("127.0.0.1"), port))
    }
    private var channel: SecureChannel? = null
    private var pending: SecureChannel? = null
    private var sequence = 0L
    private var controlCopies = 0

    val port: Int = socket.localPort
    val handshakes = AtomicInteger()
    val audio = CopyOnWriteArrayList<OpenedPacket>()
    val controls = CopyOnWriteArrayList<String>()

    @Volatile
    var answering = true
    private val worker = thread(name = "fake-desktop") { serve() }

    override fun close() {
        socket.close()
        worker.join(1_000)
    }

    private fun serve() {
        val buffer = ByteArray(2048)
        try {
            while (true) {
                val datagram = DatagramPacket(buffer, buffer.size)
                socket.receive(datagram)
                if (answering) {
                    handle(buffer.copyOf(datagram.length), datagram.socketAddress)
                }
            }
        } catch (_: IOException) {
            // The socket was closed.
        }
    }

    private fun handle(packet: ByteArray, peer: SocketAddress) {
        if (AvyProtocol.packetType(packet) == AvyProtocol.PACKET_HELLO) {
            accept(packet, peer)
            return
        }
        val isControl = AvyProtocol.packetType(packet) == AvyProtocol.PACKET_CONTROL
        if (isControl && controlCopies++ < lostControls) return
        val opened = pending?.open(packet)?.also {
            channel = pending
            pending = null
        } ?: channel?.open(packet) ?: return
        when (opened.type) {
            AvyProtocol.PACKET_AUDIO -> {
                audio += opened
                if (audio.size % 10 == 0) {
                    val status = ByteBuffer.allocate(10).putLong(opened.sequence).putShort(25)
                    reply(1, status.array(), peer)
                    reply(3, byteArrayOf(1) + "a".toByteArray() + 4 + "Horn".toByteArray(), peer)
                }
            }
            AvyProtocol.PACKET_CONTROL -> {
                controls += "${opened.kind}:${String(opened.payload)}"
                reply(2, ByteBuffer.allocate(8).putLong(opened.sequence).array(), peer)
            }
        }
    }

    private fun accept(hello: ByteArray, peer: SocketAddress) {
        val body = hello.copyOf(hello.size - AvyProtocol.MAC_LEN)
        val authKey = AvyProtocol.deriveAuthKey(token)
        val tag = AvyProtocol.hmac(authKey, AvyProtocol.HELLO_LABEL, body)
        if (!tag.contentEquals(hello.copyOfRange(body.size, hello.size))) return
        val keyPair = P256.generate()
        val nonce = ByteArray(AvyProtocol.NONCE_LEN).also { SecureRandom().nextBytes(it) }
        val nonceStart = AvyProtocol.COMMON_HEADER_LEN
        val keyStart = nonceStart + AvyProtocol.NONCE_LEN
        val acceptBody = AvyProtocol.commonHeader(AvyProtocol.PACKET_ACCEPT) +
            body.copyOfRange(nonceStart, keyStart) + nonce + P256.encode(keyPair)
        val secret = P256.sharedSecret(keyPair, body.copyOfRange(keyStart, body.size))
        val keys = AvyProtocol.deriveSessionKeys(secret, token, body, acceptBody)
        pending = SecureChannel(seal = keys.serverToClient, open = keys.clientToServer)
        handshakes.incrementAndGet()
        val acceptTag = AvyProtocol.hmac(authKey, AvyProtocol.ACCEPT_LABEL, body, acceptBody)
        send(acceptBody + acceptTag, peer)
    }

    private fun reply(kind: Int, payload: ByteArray, peer: SocketAddress) {
        sequence += 1
        channel?.let { send(it.seal(AvyProtocol.PACKET_SERVER, kind, sequence, payload), peer) }
    }

    private fun send(packet: ByteArray, peer: SocketAddress) =
        socket.send(DatagramPacket(packet, packet.size, peer))
}

fun waitUntil(timeoutMs: Long, condition: () -> Boolean): Boolean {
    val deadline = System.nanoTime() + timeoutMs * 1_000_000L
    while (System.nanoTime() < deadline) {
        if (condition()) return true
        Thread.sleep(20)
    }
    return condition()
}
