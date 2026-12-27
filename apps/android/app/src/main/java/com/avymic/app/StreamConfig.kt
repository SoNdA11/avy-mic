package com.avymic.app

import java.net.URI
import java.net.URISyntaxException

enum class StreamCodec { OPUS, PCM }

/** Validated connection parameters. The token must never be persisted or logged. */
class StreamConfig(
    val host: String,
    val port: Int,
    val token: ByteArray,
    val codec: StreamCodec = StreamCodec.OPUS,
) {
    companion object {
        /** @throws AvyProtocolException with a message suitable for the user. */
        fun parse(host: String, port: String, token: String, codec: StreamCodec): StreamConfig {
            if (host.isBlank()) throw AvyProtocolException("Enter the desktop address")
            val parsedPort = port.trim().toIntOrNull()?.takeIf { it in 1..65535 }
                ?: throw AvyProtocolException("Enter a UDP port between 1 and 65535")
            return StreamConfig(host.trim(), parsedPort, AvyProtocol.parseToken(token), codec)
        }
    }
}

/** Contents of the `avymic://pair?host=…&port=…&token=…` link shown by the desktop. */
data class PairingLink(val host: String, val port: String, val token: String) {
    companion object {
        /** Returns null when [text] is not a complete pairing link. */
        fun parse(text: String): PairingLink? {
            val uri = try {
                URI(text.trim())
            } catch (_: URISyntaxException) {
                return null
            }
            if (uri.scheme != "avymic" || uri.host != "pair") return null
            val fields = uri.query.orEmpty().split('&').associate {
                it.substringBefore('=') to it.substringAfter('=', "")
            }
            val link = PairingLink(
                host = fields["host"].orEmpty(),
                port = fields["port"].orEmpty(),
                token = fields["token"].orEmpty(),
            )
            return try {
                StreamConfig.parse(link.host, link.port, link.token, StreamCodec.OPUS)
                link
            } catch (_: AvyProtocolException) {
                null
            }
        }
    }
}
