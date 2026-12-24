package com.avymic.app

import java.security.MessageDigest
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.Mac
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

class AvyProtocolException(message: String) : Exception(message)

/** Protocol v1 primitives mirroring crates/avy-mic-protocol and docs/protocol-v1.md. */
object AvyProtocol {
    const val VERSION = 1
    const val SAMPLE_RATE_HZ = 48_000
    const val FRAMES_PER_BLOCK = 480
    const val PCM_BLOCK_BYTES = FRAMES_PER_BLOCK * 2
    const val TOKEN_LEN = 32
    const val CLIENT_NONCE_LEN = 16
    const val SERVER_NONCE_LEN = 16
    const val MAC_LEN = 32

    const val HELLO_PACKET_LEN = 4 + 1 + 1 + CLIENT_NONCE_LEN + MAC_LEN
    const val ACCEPT_PACKET_LEN = 4 + 1 + 1 + CLIENT_NONCE_LEN + SERVER_NONCE_LEN + MAC_LEN
    const val AUDIO_HEADER_LEN = 18
    const val AUDIO_PACKET_LEN = AUDIO_HEADER_LEN + PCM_BLOCK_BYTES + 16

    private const val PACKET_HELLO = 1
    private const val PACKET_ACCEPT = 2
    private const val PACKET_AUDIO = 3
    private const val CODEC_PCM16 = 0

    private val MAGIC = byteArrayOf(
        'A'.code.toByte(),
        'V'.code.toByte(),
        'Y'.code.toByte(),
        'M'.code.toByte(),
    )
    private val HELLO_LABEL = "avy-mic/v1/hello".toByteArray(Charsets.US_ASCII)
    private val ACCEPT_LABEL = "avy-mic/v1/accept".toByteArray(Charsets.US_ASCII)
    private val AUTH_SALT = "avy-mic/v1/auth-salt".toByteArray(Charsets.US_ASCII)
    private val AUTH_INFO = "avy-mic/v1/auth-key".toByteArray(Charsets.US_ASCII)
    private val SESSION_SALT = "avy-mic/v1/session-salt".toByteArray(Charsets.US_ASCII)
    private val SESSION_ROOT_INFO = "avy-mic/v1/session-root".toByteArray(Charsets.US_ASCII)
    private val DIRECTION_SALT = "avy-mic/v1/direction-salt".toByteArray(Charsets.US_ASCII)
    private val CLIENT_TO_SERVER_INFO = "avy-mic/v1/client-to-server".toByteArray(Charsets.US_ASCII)

    fun parseToken(text: String): ByteArray {
        val trimmed = text.trim()
        if (trimmed.length != TOKEN_LEN * 2) {
            throw AvyProtocolException("session token must be 64 hexadecimal characters")
        }
        val bytes = ByteArray(TOKEN_LEN)
        for (index in bytes.indices) {
            val high = Character.digit(trimmed[index * 2], 16)
            val low = Character.digit(trimmed[index * 2 + 1], 16)
            if (high < 0 || low < 0) {
                throw AvyProtocolException("session token contains non-hexadecimal characters")
            }
            bytes[index] = ((high shl 4) or low).toByte()
        }
        return bytes
    }

    private fun hmacSha256(key: ByteArray, vararg parts: ByteArray): ByteArray {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(key, "HmacSHA256"))
        for (part in parts) {
            mac.update(part)
        }
        return mac.doFinal()
    }

    /** HKDF-SHA256 extract + expand to 32 bytes. */
    private fun hkdf32(salt: ByteArray, ikm: ByteArray, info: ByteArray): ByteArray {
        val prk = hmacSha256(salt, ikm)
        return hmacSha256(prk, info, byteArrayOf(1))
    }

    private fun deriveAuthKey(token: ByteArray): ByteArray = hkdf32(AUTH_SALT, token, AUTH_INFO)

    private fun deriveClientToServerKey(
        token: ByteArray,
        clientNonce: ByteArray,
        serverNonce: ByteArray,
    ): ByteArray {
        val root = hkdf32(SESSION_SALT, token, SESSION_ROOT_INFO + clientNonce + serverNonce)
        return hkdf32(DIRECTION_SALT, root, CLIENT_TO_SERVER_INFO)
    }

    private fun writeLongBigEndian(target: ByteArray, offset: Int, value: Long) {
        for (index in 0 until 8) {
            target[offset + index] = (value ushr (56 - 8 * index)).toByte()
        }
    }

    private fun regionEquals(left: ByteArray, leftOffset: Int, right: ByteArray): Boolean {
        if (left.size < leftOffset + right.size) return false
        for (index in right.indices) {
            if (left[leftOffset + index] != right[index]) return false
        }
        return true
    }

    class ClientHandshake(private val token: ByteArray) {
        private val random = SecureRandom()
        val clientNonce: ByteArray = ByteArray(CLIENT_NONCE_LEN).also { random.nextBytes(it) }
        private val authKey: ByteArray = deriveAuthKey(token)

        fun helloPacket(): ByteArray {
            val packet = ByteArray(HELLO_PACKET_LEN)
            System.arraycopy(MAGIC, 0, packet, 0, MAGIC.size)
            packet[4] = VERSION.toByte()
            packet[5] = PACKET_HELLO.toByte()
            System.arraycopy(clientNonce, 0, packet, 6, CLIENT_NONCE_LEN)
            val tag = hmacSha256(authKey, HELLO_LABEL, clientNonce)
            System.arraycopy(tag, 0, packet, 6 + CLIENT_NONCE_LEN, MAC_LEN)
            return packet
        }

        /** Validates the accept packet and returns the AES-256-GCM media key. */
        fun accept(packet: ByteArray, length: Int): ByteArray {
            if (length != ACCEPT_PACKET_LEN) {
                throw AvyProtocolException("unexpected accept packet length")
            }
            if (!regionEquals(packet, 0, MAGIC)) throw AvyProtocolException("bad magic")
            if ((packet[4].toInt() and 0xFF) != VERSION) {
                throw AvyProtocolException("unsupported protocol version")
            }
            if ((packet[5].toInt() and 0xFF) != PACKET_ACCEPT) {
                throw AvyProtocolException("unexpected packet type")
            }
            val clientNonceOffset = 6
            val serverNonceOffset = clientNonceOffset + CLIENT_NONCE_LEN
            val tagOffset = serverNonceOffset + SERVER_NONCE_LEN
            val echoedNonce = packet.copyOfRange(clientNonceOffset, serverNonceOffset)
            if (!MessageDigest.isEqual(echoedNonce, clientNonce)) {
                throw AvyProtocolException("client nonce does not match hello")
            }
            val serverNonce = packet.copyOfRange(serverNonceOffset, tagOffset)
            val receivedTag = packet.copyOfRange(tagOffset, tagOffset + MAC_LEN)
            val expectedTag = hmacSha256(authKey, ACCEPT_LABEL, clientNonce, serverNonce)
            if (!MessageDigest.isEqual(expectedTag, receivedTag)) {
                throw AvyProtocolException("accept authentication failed")
            }
            return deriveClientToServerKey(token, clientNonce, serverNonce)
        }
    }

    class AudioSealer(key: ByteArray) {
        private val keySpec = SecretKeySpec(key, "AES")
        private val cipher: Cipher = Cipher.getInstance("AES/GCM/NoPadding")
        private val header = ByteArray(AUDIO_HEADER_LEN).also { header ->
            System.arraycopy(MAGIC, 0, header, 0, MAGIC.size)
            header[4] = VERSION.toByte()
            header[5] = PACKET_AUDIO.toByte()
            header[6] = CODEC_PCM16.toByte()
            header[7] = 0
            header[16] = ((PCM_BLOCK_BYTES ushr 8) and 0xFF).toByte()
            header[17] = (PCM_BLOCK_BYTES and 0xFF).toByte()
        }
        private val nonce = ByteArray(12)

        /** Encrypts one 960-byte PCM16 block into a 994-byte audio datagram. */
        fun seal(sequence: Long, pcm: ByteArray): ByteArray {
            if (sequence <= 0L) throw AvyProtocolException("audio sequence must be positive")
            if (pcm.size != PCM_BLOCK_BYTES) {
                throw AvyProtocolException("PCM block must be $PCM_BLOCK_BYTES bytes")
            }
            writeLongBigEndian(header, 8, sequence)
            nonce.fill(0)
            writeLongBigEndian(nonce, 4, sequence)
            cipher.init(Cipher.ENCRYPT_MODE, keySpec, GCMParameterSpec(128, nonce))
            cipher.updateAAD(header)
            val ciphertext = cipher.doFinal(pcm)
            val packet = ByteArray(AUDIO_HEADER_LEN + ciphertext.size)
            System.arraycopy(header, 0, packet, 0, AUDIO_HEADER_LEN)
            System.arraycopy(ciphertext, 0, packet, AUDIO_HEADER_LEN, ciphertext.size)
            return packet
        }
    }
}
