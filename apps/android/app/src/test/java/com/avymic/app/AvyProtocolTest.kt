package com.avymic.app

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test

class AvyProtocolTest {
    private fun ByteArray.hex() = joinToString("") { "%02x".format(it) }

    /** Same vector as crates/avy-mic-protocol/src/crypto.rs. */
    @Test
    fun keyScheduleMatchesTheCrossPlatformVector() {
        val token = ByteArray(32) { it.toByte() }
        assertEquals(
            "26fdd715293b27d8cbe9a7282bb26dc8557d0fd935de97925b9667d37965f874",
            AvyProtocol.deriveAuthKey(token).hex(),
        )
        val keys = AvyProtocol.deriveSessionKeys(
            ByteArray(32) { 7 },
            token,
            "hello-body".toByteArray(),
            "accept-body".toByteArray(),
        )
        assertEquals(
            "85b455bf344c146425064555ed28bd0827ec06882238207b7231e3e693e59a7b",
            keys.clientToServer.hex(),
        )
        assertEquals(
            "e460eb1262c531472bfbd382ed5fcef2b10085d317afbbdeca0c7758be6f9f91",
            keys.serverToClient.hex(),
        )
    }

    @Test
    fun sealedPacketsRejectTamperingReplayAndReflection() {
        val up = ByteArray(32) { 1 }
        val down = ByteArray(32) { 2 }
        val phone = SecureChannel(seal = up, open = down)
        val desktop = SecureChannel(seal = down, open = up)
        val packet = phone.seal(AvyProtocol.PACKET_AUDIO, 1, 5, byteArrayOf(9, 8))

        assertNull(phone.open(packet))
        for (index in packet.indices) {
            val tampered = packet.copyOf().also { it[index] = (it[index].toInt() xor 1).toByte() }
            assertNull("byte $index", desktop.open(tampered))
        }
        assertArrayEquals(byteArrayOf(9, 8), desktop.open(packet)?.payload)
        assertNull(desktop.open(packet))
    }

    @Test
    fun handshakeRejectsPointsOutsideTheCurve() {
        val point = ByteArray(65) { 1 }.also { it[0] = 4 }
        assertThrows(AvyProtocolException::class.java) {
            P256.sharedSecret(P256.generate(), point)
        }
    }

    @Test
    fun decodesServerMessagesAndRejectsTruncatedOnes() {
        assertEquals(
            ServerMessage.Status(258, 1000),
            ServerMessage.decode(1, byteArrayOf(0, 0, 0, 0, 0, 0, 1, 2, 3, 0xE8.toByte())),
        )
        val pads = byteArrayOf(1, 'a'.code.toByte(), 2) + "é".toByteArray()
        assertEquals(ServerMessage.Pads(listOf(Pad("a", "é"))), ServerMessage.decode(3, pads))
        assertNull(ServerMessage.decode(3, pads.copyOf(pads.size - 1)))
        assertNull(ServerMessage.decode(1, ByteArray(9)))
        assertNull(ServerMessage.decode(99, ByteArray(0)))
    }

    @Test
    fun parsesOnlyCompletePairingLinks() {
        val token = "ab".repeat(32)
        assertEquals(
            PairingLink("192.0.2.7", "47800", token),
            PairingLink.parse("avymic://pair?host=192.0.2.7&port=47800&token=$token"),
        )
        listOf(
            "https://pair?host=192.0.2.7&port=47800&token=$token",
            "avymic://pair?host=192.0.2.7&port=0&token=$token",
            "avymic://pair?host=192.0.2.7&port=47800&token=abc",
            "avymic://pair",
            "not a link",
        ).forEach { assertNull(it, PairingLink.parse(it)) }
    }
}
