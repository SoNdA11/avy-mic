package com.avymic.app

import android.Manifest
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.rule.GrantPermissionRule
import kotlin.math.PI
import kotlin.math.sin
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Runs the real microphone and codec against a receiver inside the test. */
@RunWith(AndroidJUnit4::class)
class MicStreamerTest {
    @get:Rule
    val permissionRule: GrantPermissionRule =
        GrantPermissionRule.grant(Manifest.permission.RECORD_AUDIO)

    private val token = ByteArray(32) { 5 }

    @Test(timeout = 60_000L)
    fun streamsControlsAndSurvivesDesktopRestart() {
        val state = MutableStateFlow(StreamState())
        val first = FakeDesktop(token)
        val streamer = MicStreamer(StreamConfig("127.0.0.1", first.port, token), state)
        streamer.start()
        try {
            assertTrue("${state.value}", waitUntil(8_000) { first.audio.size >= 100 })
            assertTrue(first.audio.all { it.kind == AvyProtocol.CODEC_OPUS })
            assertTrue(waitUntil(2_000) { state.value.pads == listOf(Pad("a", "Horn")) })
            assertEquals(StreamPhase.STREAMING, state.value.phase)
            assertTrue(streamer.sendControl(AvyProtocol.CONTROL_PLAY, "a"))
            assertTrue(waitUntil(2_000) { first.controls.contains("1:a") })

            first.close()
            assertTrue(waitUntil(6_000) { state.value.phase == StreamPhase.RECONNECTING })
            assertFalse(streamer.sendControl(AvyProtocol.CONTROL_PLAY, "a"))
            FakeDesktop(token, first.port).use { second ->
                assertTrue("${state.value}", waitUntil(12_000) { second.audio.size >= 50 })
                streamer.stop()
                assertEquals(StreamPhase.STOPPED, state.value.phase)
            }
        } finally {
            streamer.stop()
            first.close()
        }
    }

    @Test
    fun encodesFasterThanRealTime() {
        val blocks = 500
        val samples = ShortArray(AvyProtocol.FRAMES_PER_BLOCK) {
            (8_000 * sin(2 * PI * 440 * it / AvyProtocol.SAMPLE_RATE_HZ)).toInt().toShort()
        }
        OpusEncoder().use { encoder ->
            val started = System.nanoTime()
            val bytes = (1..blocks).sumOf { encoder.encode(samples).size }
            val elapsedMs = (System.nanoTime() - started) / 1_000_000
            assertTrue("$bytes bytes", bytes in 1..blocks * 200)
            assertTrue("$elapsedMs ms", elapsedMs < blocks * 10 / 4)
        }
    }
}
