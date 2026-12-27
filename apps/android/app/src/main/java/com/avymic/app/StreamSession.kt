package com.avymic.app

import java.io.IOException
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.PortUnreachableException
import java.net.SocketTimeoutException
import kotlin.concurrent.thread

/**
 * Authenticated UDP session with the desktop.
 *
 * Audio is sent from the capture thread. A receiver thread handles desktop
 * messages, control retransmission and key renewal.
 */
class StreamSession private constructor(
    private val socket: DatagramSocket,
    private val token: ByteArray,
    initialChannel: SecureChannel,
    private val onMessage: (ServerMessage) -> Unit,
    private val rekeyIntervalMs: Long,
) : AutoCloseable {
    private class PendingControl(val sequence: Long, val packet: ByteArray) {
        var attempts = 1
        var nextSendMs = nowMs() + CONTROL_RETRY_MS
    }

    private class PendingRekey(val handshake: ClientHandshake) {
        val deadlineMs = nowMs() + HANDSHAKE_TIMEOUT_MS
        var nextSendMs = 0L
    }

    @Volatile
    private var channel = initialChannel

    @Volatile
    private var lastHeardMs = nowMs()

    @Volatile
    private var closed = false

    private var audioSequence = 0L
    private val controlLock = Any()
    private var controlSequence = 0L
    private val pendingControls = mutableListOf<PendingControl>()
    private val receiver = thread(name = "avy-mic-receive") { receiveLoop() }

    /** False once the desktop has been silent for too long. */
    val isAlive: Boolean
        get() = !closed && nowMs() - lastHeardMs < LIVENESS_TIMEOUT_MS

    fun sendAudio(codec: Int, payload: ByteArray) {
        audioSequence += 1
        send(channel.seal(AvyProtocol.PACKET_AUDIO, codec, audioSequence, payload))
    }

    /** Sends a soundboard action and repeats it until the desktop confirms it. */
    fun sendControl(action: Int, padId: String): Boolean {
        val payload = padId.toByteArray(Charsets.UTF_8)
        if (closed || payload.size > AvyProtocol.MAX_PAD_ID_BYTES) return false
        synchronized(controlLock) {
            controlSequence += 1
            val packet =
                channel.seal(AvyProtocol.PACKET_CONTROL, action, controlSequence, payload)
            pendingControls += PendingControl(controlSequence, packet)
            send(packet)
        }
        return true
    }

    override fun close() {
        closed = true
        socket.close()
        receiver.join(1_000)
    }

    /** Losing a packet is normal; a lasting failure is detected by [isAlive]. */
    private fun send(packet: ByteArray) {
        try {
            socket.send(DatagramPacket(packet, packet.size))
        } catch (_: IOException) {
        }
    }

    private fun receiveLoop() {
        val buffer = ByteArray(AvyProtocol.MAX_PACKET_LEN)
        var nextRekeyMs = nowMs() + rekeyIntervalMs
        var rekey: PendingRekey? = null
        socket.soTimeout = POLL_INTERVAL_MS
        while (!closed) {
            retransmitControls()
            if (rekey == null && nowMs() >= nextRekeyMs) {
                rekey = PendingRekey(ClientHandshake(token))
            }
            rekey?.let {
                if (nowMs() >= it.deadlineMs) {
                    rekey = null
                    nextRekeyMs = nowMs() + REKEY_RETRY_MS
                } else if (nowMs() >= it.nextSendMs) {
                    send(it.handshake.hello)
                    it.nextSendMs = nowMs() + HANDSHAKE_RETRY_MS
                }
            }

            val packet = try {
                DatagramPacket(buffer, buffer.size).also(socket::receive)
            } catch (_: SocketTimeoutException) {
                continue
            } catch (_: IOException) {
                // Reported ICMP errors return immediately; avoid spinning on them.
                if (!closed) Thread.sleep(POLL_INTERVAL_MS.toLong())
                continue
            }
            val bytes = buffer.copyOf(packet.length)
            if (AvyProtocol.packetType(bytes) == AvyProtocol.PACKET_ACCEPT) {
                val renewed = rekey?.handshake?.let { acceptOrNull(it, bytes) } ?: continue
                synchronized(controlLock) {
                    channel = renewed
                    pendingControls.clear()
                }
                rekey = null
                nextRekeyMs = nowMs() + rekeyIntervalMs
                continue
            }
            val opened = channel.open(bytes) ?: continue
            if (opened.type != AvyProtocol.PACKET_SERVER) continue
            lastHeardMs = nowMs()
            val message = ServerMessage.decode(opened.kind, opened.payload) ?: continue
            if (message is ServerMessage.ControlAck) {
                synchronized(controlLock) {
                    pendingControls.removeAll { it.sequence == message.sequence }
                }
            }
            onMessage(message)
        }
    }

    private fun retransmitControls() = synchronized(controlLock) {
        val now = nowMs()
        for (control in pendingControls) {
            if (now >= control.nextSendMs) {
                send(control.packet)
                control.attempts += 1
                control.nextSendMs = now + CONTROL_RETRY_MS
            }
        }
        pendingControls.removeAll { it.attempts >= CONTROL_ATTEMPTS }
    }

    companion object {
        private const val POLL_INTERVAL_MS = 20
        private const val CONTROL_RETRY_MS = 60L
        private const val CONTROL_ATTEMPTS = 15
        private const val HANDSHAKE_RETRY_MS = 200L
        private const val HANDSHAKE_TIMEOUT_MS = 3_000L
        private const val LIVENESS_TIMEOUT_MS = 3_000L
        private const val REKEY_INTERVAL_MS = 10 * 60_000L
        private const val REKEY_RETRY_MS = 30_000L

        private fun nowMs() = System.nanoTime() / 1_000_000L

        private fun acceptOrNull(handshake: ClientHandshake, packet: ByteArray): SecureChannel? =
            try {
                handshake.accept(packet)
            } catch (_: AvyProtocolException) {
                null
            }

        /**
         * Blocks until the desktop accepts, [shouldContinue] turns false or the
         * attempt times out.
         *
         * @throws IOException with a message suitable for the user.
         */
        fun connect(
            config: StreamConfig,
            onMessage: (ServerMessage) -> Unit,
            rekeyIntervalMs: Long = REKEY_INTERVAL_MS,
            shouldContinue: () -> Boolean,
        ): StreamSession {
            val address = try {
                InetAddress.getByName(config.host)
            } catch (_: IOException) {
                throw IOException("Unknown desktop address")
            }
            val socket = DatagramSocket()
            try {
                socket.connect(address, config.port)
                val channel = handshake(socket, config.token, shouldContinue)
                return StreamSession(socket, config.token, channel, onMessage, rekeyIntervalMs)
            } catch (error: Throwable) {
                socket.close()
                throw error
            }
        }

        private fun handshake(
            socket: DatagramSocket,
            token: ByteArray,
            shouldContinue: () -> Boolean,
        ): SecureChannel {
            val handshake = ClientHandshake(token)
            val buffer = ByteArray(AvyProtocol.MAX_PACKET_LEN)
            val deadline = nowMs() + HANDSHAKE_TIMEOUT_MS
            var failure: IOException? = null
            while (shouldContinue() && nowMs() < deadline) {
                val retryAt = nowMs() + HANDSHAKE_RETRY_MS
                try {
                    socket.send(DatagramPacket(handshake.hello, handshake.hello.size))
                    while (nowMs() < retryAt) {
                        socket.soTimeout = (retryAt - nowMs()).coerceAtLeast(1L).toInt()
                        val packet = DatagramPacket(buffer, buffer.size)
                        socket.receive(packet)
                        acceptOrNull(handshake, buffer.copyOf(packet.length))?.let { return it }
                    }
                } catch (_: SocketTimeoutException) {
                } catch (error: IOException) {
                    failure = error
                    Thread.sleep((retryAt - nowMs()).coerceAtLeast(0L))
                }
            }
            throw IOException(describe(failure))
        }

        private fun describe(failure: IOException?): String {
            val text = failure?.message.orEmpty()
            return when {
                failure is PortUnreachableException || "ECONNREFUSED" in text ->
                    "The desktop receiver is not running"
                "EHOSTUNREACH" in text ->
                    "Desktop unreachable: check the address and its firewall (UDP)"
                "ENETUNREACH" in text -> "No network connection"
                else -> "No answer: check address, token and desktop firewall (UDP)"
            }
        }
    }
}
