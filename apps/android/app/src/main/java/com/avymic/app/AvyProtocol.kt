package com.avymic.app

import java.math.BigInteger
import java.nio.ByteBuffer
import java.security.AlgorithmParameters
import java.security.GeneralSecurityException
import java.security.KeyFactory
import java.security.KeyPair
import java.security.KeyPairGenerator
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.interfaces.ECPublicKey
import java.security.spec.ECGenParameterSpec
import java.security.spec.ECParameterSpec
import java.security.spec.ECPoint
import java.security.spec.ECPublicKeySpec
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyAgreement
import javax.crypto.Mac
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

class AvyProtocolException(message: String) : Exception(message)

/** Protocol v2 primitives mirroring crates/avy-mic-protocol and docs/protocol-v2.md. */
object AvyProtocol {
    const val VERSION = 2
    const val SAMPLE_RATE_HZ = 48_000
    const val FRAMES_PER_BLOCK = 480
    const val TOKEN_LEN = 32
    const val NONCE_LEN = 16
    const val PUBLIC_KEY_LEN = 65
    const val MAC_LEN = 32
    const val COMMON_HEADER_LEN = 6
    const val HELLO_PACKET_LEN = COMMON_HEADER_LEN + NONCE_LEN + PUBLIC_KEY_LEN + MAC_LEN
    const val ACCEPT_PACKET_LEN = COMMON_HEADER_LEN + 2 * NONCE_LEN + PUBLIC_KEY_LEN + MAC_LEN
    const val SEALED_HEADER_LEN = 16
    const val TAG_LEN = 16
    const val MAX_PACKET_LEN = SEALED_HEADER_LEN + 1024 + TAG_LEN
    const val MAX_PAD_ID_BYTES = 64

    const val PACKET_HELLO = 1
    const val PACKET_ACCEPT = 2
    const val PACKET_AUDIO = 3
    const val PACKET_CONTROL = 4
    const val PACKET_SERVER = 5

    const val CODEC_PCM16 = 0
    const val CODEC_OPUS = 1

    const val CONTROL_PLAY = 1
    const val CONTROL_STOP = 2
    const val CONTROL_STOP_ALL = 3

    private val MAGIC = "AVYM".toByteArray(Charsets.US_ASCII)
    internal val HELLO_LABEL = label("hello")
    internal val ACCEPT_LABEL = label("accept")

    private fun label(name: String) = "avy-mic/v2/$name".toByteArray(Charsets.US_ASCII)

    fun parseToken(text: String): ByteArray {
        val trimmed = text.trim()
        if (trimmed.length != TOKEN_LEN * 2) {
            throw AvyProtocolException("Token must have 64 hexadecimal characters")
        }
        return ByteArray(TOKEN_LEN) { index ->
            val high = Character.digit(trimmed[index * 2], 16)
            val low = Character.digit(trimmed[index * 2 + 1], 16)
            if (high < 0 || low < 0) {
                throw AvyProtocolException("Token contains non-hexadecimal characters")
            }
            ((high shl 4) or low).toByte()
        }
    }

    /** Returns the packet type, or null when the packet is not protocol v2. */
    fun packetType(packet: ByteArray): Int? {
        if (packet.size < COMMON_HEADER_LEN || packet[4].toInt() != VERSION) return null
        if (MAGIC.indices.any { packet[it] != MAGIC[it] }) return null
        return packet[5].toInt()
    }

    internal fun commonHeader(type: Int): ByteArray =
        MAGIC + byteArrayOf(VERSION.toByte(), type.toByte())

    internal fun hmac(key: ByteArray, vararg parts: ByteArray): ByteArray {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(key, "HmacSHA256"))
        parts.forEach(mac::update)
        return mac.doFinal()
    }

    /** HKDF-SHA256 expansion to exactly one 32-byte block. */
    private fun expand(prk: ByteArray, info: ByteArray) = hmac(prk, info, byteArrayOf(1))

    internal fun deriveAuthKey(token: ByteArray): ByteArray =
        expand(hmac(label("auth-salt"), token), label("auth-key"))

    class SessionKeys(val clientToServer: ByteArray, val serverToClient: ByteArray)

    internal fun deriveSessionKeys(
        sharedSecret: ByteArray,
        token: ByteArray,
        helloBody: ByteArray,
        acceptBody: ByteArray,
    ): SessionKeys {
        val transcript = MessageDigest.getInstance("SHA-256").run {
            update(helloBody)
            digest(acceptBody)
        }
        val prk = hmac(label("session-salt"), sharedSecret, token)
        return SessionKeys(
            expand(prk, label("client-to-server") + transcript),
            expand(prk, label("server-to-client") + transcript),
        )
    }
}

/** P-256 key agreement with uncompressed SEC1 public keys. */
internal object P256 {
    private const val FIELD_LEN = 32

    private val params: ECParameterSpec = AlgorithmParameters.getInstance("EC").run {
        init(ECGenParameterSpec("secp256r1"))
        getParameterSpec(ECParameterSpec::class.java)
    }

    fun generate(): KeyPair = KeyPairGenerator.getInstance("EC").run {
        initialize(ECGenParameterSpec("secp256r1"))
        generateKeyPair()
    }

    fun encode(key: KeyPair): ByteArray {
        val point = (key.public as ECPublicKey).w
        return byteArrayOf(4) + fixed(point.affineX) + fixed(point.affineY)
    }

    fun sharedSecret(own: KeyPair, peer: ByteArray): ByteArray {
        val x = BigInteger(1, peer.copyOfRange(1, 1 + FIELD_LEN))
        val y = BigInteger(1, peer.copyOfRange(1 + FIELD_LEN, 1 + 2 * FIELD_LEN))
        if (peer[0].toInt() != 4 || !isOnCurve(x, y)) {
            throw AvyProtocolException("Desktop sent an invalid key")
        }
        val key = KeyFactory.getInstance("EC")
            .generatePublic(ECPublicKeySpec(ECPoint(x, y), params))
        return KeyAgreement.getInstance("ECDH").run {
            init(own.private)
            doPhase(key, true)
            generateSecret()
        }
    }

    /** Not every JCA provider validates imported points. */
    private fun isOnCurve(x: BigInteger, y: BigInteger): Boolean {
        val p = (params.curve.field as java.security.spec.ECFieldFp).p
        if (x >= p || y >= p) return false
        val right = x.pow(3).add(params.curve.a.multiply(x)).add(params.curve.b).mod(p)
        return y.pow(2).mod(p) == right
    }

    private fun fixed(value: BigInteger): ByteArray {
        val bytes = value.toByteArray()
        val start = maxOf(0, bytes.size - FIELD_LEN)
        val result = ByteArray(FIELD_LEN)
        bytes.copyInto(result, FIELD_LEN - (bytes.size - start), start)
        return result
    }
}

/** One handshake attempt; retransmissions must resend [hello] unchanged. */
class ClientHandshake(private val token: ByteArray) {
    private val authKey = AvyProtocol.deriveAuthKey(token)
    private val keyPair = P256.generate()
    private val clientNonce = ByteArray(AvyProtocol.NONCE_LEN).also { SecureRandom().nextBytes(it) }
    private val helloBody =
        AvyProtocol.commonHeader(AvyProtocol.PACKET_HELLO) + clientNonce + P256.encode(keyPair)
    val hello: ByteArray =
        helloBody + AvyProtocol.hmac(authKey, AvyProtocol.HELLO_LABEL, helloBody)

    /** Validates the accept packet and returns the client side of the channel. */
    fun accept(packet: ByteArray): SecureChannel {
        if (packet.size != AvyProtocol.ACCEPT_PACKET_LEN ||
            AvyProtocol.packetType(packet) != AvyProtocol.PACKET_ACCEPT
        ) {
            throw AvyProtocolException("Desktop sent an invalid handshake")
        }
        val body = packet.copyOf(packet.size - AvyProtocol.MAC_LEN)
        val tag = packet.copyOfRange(body.size, packet.size)
        val expected = AvyProtocol.hmac(authKey, AvyProtocol.ACCEPT_LABEL, helloBody, body)
        if (!MessageDigest.isEqual(tag, expected)) {
            throw AvyProtocolException("Desktop could not be authenticated")
        }
        val serverKey = body.copyOfRange(body.size - AvyProtocol.PUBLIC_KEY_LEN, body.size)
        val keys = AvyProtocol.deriveSessionKeys(
            P256.sharedSecret(keyPair, serverKey),
            token,
            helloBody,
            body,
        )
        return SecureChannel(seal = keys.clientToServer, open = keys.serverToClient)
    }
}

/** Decrypted packet contents. */
class OpenedPacket(val type: Int, val kind: Int, val sequence: Long, val payload: ByteArray)

/** Sealed packets of one session. Thread-safe. */
class SecureChannel(seal: ByteArray, open: ByteArray) {
    private val sealKey = SecretKeySpec(seal, "AES")
    private val openKey = SecretKeySpec(open, "AES")
    private val sealCipher = Cipher.getInstance(TRANSFORMATION)
    private val openCipher = Cipher.getInstance(TRANSFORMATION)
    private val highestOpened = HashMap<Int, Long>()

    /** Never call twice with the same type and sequence but different data. */
    fun seal(type: Int, kind: Int, sequence: Long, payload: ByteArray): ByteArray {
        val header = AvyProtocol.commonHeader(type) + byteArrayOf(kind.toByte(), 0) +
            ByteBuffer.allocate(8).putLong(sequence).array()
        return synchronized(sealCipher) {
            sealCipher.init(Cipher.ENCRYPT_MODE, sealKey, parameters(type, sequence))
            sealCipher.updateAAD(header)
            header + sealCipher.doFinal(payload)
        }
    }

    /**
     * Returns null for packets that are malformed, forged or older than the
     * newest accepted packet of the same type.
     */
    fun open(packet: ByteArray): OpenedPacket? {
        val type = AvyProtocol.packetType(packet) ?: return null
        if (packet.size < AvyProtocol.SEALED_HEADER_LEN + AvyProtocol.TAG_LEN) return null
        val sequence = ByteBuffer.wrap(packet, 8, 8).long
        synchronized(openCipher) {
            if (sequence <= (highestOpened[type] ?: 0L)) return null
            val payload = try {
                openCipher.init(Cipher.DECRYPT_MODE, openKey, parameters(type, sequence))
                openCipher.updateAAD(packet, 0, AvyProtocol.SEALED_HEADER_LEN)
                openCipher.doFinal(
                    packet,
                    AvyProtocol.SEALED_HEADER_LEN,
                    packet.size - AvyProtocol.SEALED_HEADER_LEN,
                )
            } catch (_: AEADBadTagException) {
                return null
            } catch (_: GeneralSecurityException) {
                return null
            }
            highestOpened[type] = sequence
            return OpenedPacket(type, packet[6].toInt(), sequence, payload)
        }
    }

    private fun parameters(type: Int, sequence: Long) = GCMParameterSpec(
        AvyProtocol.TAG_LEN * 8,
        ByteBuffer.allocate(12).putInt(type).putLong(sequence).array(),
    )

    private companion object {
        const val TRANSFORMATION = "AES/GCM/NoPadding"
    }
}

data class Pad(val id: String, val label: String)

/** Messages on the encrypted desktop-to-phone channel. */
sealed interface ServerMessage {
    data class Status(val highestSequence: Long, val lossPermille: Int) : ServerMessage
    data class ControlAck(val sequence: Long) : ServerMessage
    data class Pads(val pads: List<Pad>) : ServerMessage

    companion object {
        /** Returns null for unknown or malformed messages. */
        fun decode(kind: Int, payload: ByteArray): ServerMessage? {
            val buffer = ByteBuffer.wrap(payload)
            return when {
                kind == 1 && payload.size == 10 ->
                    Status(buffer.long, buffer.short.toInt() and 0xFFFF)
                kind == 2 && payload.size == 8 -> ControlAck(buffer.long)
                kind == 3 -> decodePads(buffer)
                else -> null
            }
        }

        private fun decodePads(buffer: ByteBuffer): Pads? {
            fun field(): String? {
                if (!buffer.hasRemaining()) return null
                val length = buffer.get().toInt() and 0xFF
                if (length > buffer.remaining()) return null
                return String(ByteArray(length).also { buffer.get(it) }, Charsets.UTF_8)
            }
            val pads = mutableListOf<Pad>()
            while (buffer.hasRemaining()) {
                pads += Pad(field() ?: return null, field() ?: return null)
            }
            return Pads(pads)
        }
    }
}
