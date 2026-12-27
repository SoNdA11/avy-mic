package com.avymic.app

import java.io.IOException
import java.util.concurrent.CopyOnWriteArrayList
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class StreamSessionTest {
    private val token = ByteArray(32) { 3 }
    private val messages = CopyOnWriteArrayList<ServerMessage>()

    private fun connect(port: Int, rekeyMs: Long = 60_000, token: ByteArray = this.token) =
        StreamSession.connect(
            StreamConfig("127.0.0.1", port, token),
            { messages += it },
            rekeyMs,
        ) { true }

    @Test
    fun retransmitsLostControls() {
        FakeDesktop(token, lostControls = 3).use { desktop ->
            connect(desktop.port).use { session ->
                assertTrue(session.sendControl(AvyProtocol.CONTROL_PLAY, "pad"))
                assertTrue(waitUntil(2_000) { messages.contains(ServerMessage.ControlAck(1)) })
                Thread.sleep(200)
                assertEquals(listOf("1:pad"), desktop.controls.toList())
                assertFalse(session.sendControl(AvyProtocol.CONTROL_PLAY, "x".repeat(65)))
            }
        }
    }

    @Test
    fun renewsKeysWithoutInterruptingTheAudioSequence() {
        FakeDesktop(token).use { desktop ->
            connect(desktop.port, rekeyMs = 200).use { session ->
                repeat(100) {
                    session.sendAudio(AvyProtocol.CODEC_PCM16, ByteArray(960))
                    Thread.sleep(10)
                }
                assertTrue(waitUntil(1_000) { desktop.audio.size == 100 })
                assertTrue("handshakes ${desktop.handshakes}", desktop.handshakes.get() >= 3)
                assertEquals((1L..100L).toList(), desktop.audio.map { it.sequence })
                assertTrue(messages.contains(ServerMessage.Pads(listOf(Pad("a", "Horn")))))
            }
        }
    }

    @Test
    fun detectsASilentDesktop() {
        FakeDesktop(token).use { desktop ->
            connect(desktop.port).use { session ->
                desktop.answering = false
                assertTrue(session.isAlive)
                assertTrue(waitUntil(4_000) { !session.isAlive })
            }
        }
    }

    @Test
    fun explainsFailedConnections() {
        FakeDesktop(token).use { desktop ->
            val error = assertThrows(IOException::class.java) {
                connect(desktop.port, token = ByteArray(32) { 9 })
            }
            assertTrue(error.message, "token" in error.message.orEmpty())
        }
    }
}
