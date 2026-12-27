package com.avymic.app

import android.Manifest
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Process
import androidx.annotation.RequiresPermission
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.concurrent.thread
import kotlin.math.abs
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update

enum class StreamPhase { STOPPED, CONNECTING, STREAMING, RECONNECTING }

data class StreamState(
    val phase: StreamPhase = StreamPhase.STOPPED,
    /** Last problem worth showing to the user. */
    val error: String? = null,
    val muted: Boolean = false,
    /** Peak of the captured signal, 0..1. */
    val level: Float = 0f,
    val lossPermille: Int = 0,
    val pads: List<Pad> = emptyList(),
) {
    val isRunning get() = phase != StreamPhase.STOPPED
}

/**
 * Captures the microphone and streams it, reconnecting with exponential backoff
 * until stopped. Progress is published through [state].
 */
class MicStreamer(
    private val config: StreamConfig,
    private val state: MutableStateFlow<StreamState>,
) {
    @Volatile
    private var running = true

    @Volatile
    private var session: StreamSession? = null

    @Volatile
    private var lossPercent = 0

    private var worker: Thread? = null

    @RequiresPermission(Manifest.permission.RECORD_AUDIO)
    fun start() {
        check(worker == null) { "a streamer cannot be restarted" }
        state.value = StreamState(phase = StreamPhase.CONNECTING)
        worker = thread(name = "avy-mic-capture") { run() }
    }

    /** Stops capture and waits for the microphone to be released. */
    fun stop() {
        running = false
        worker?.interrupt()
        worker?.join(STOP_TIMEOUT_MS)
    }

    fun setMuted(muted: Boolean) = state.update { it.copy(muted = muted) }

    /** Returns false when there is no connected desktop. */
    fun sendControl(action: Int, padId: String = ""): Boolean =
        session?.sendControl(action, padId) == true

    @RequiresPermission(Manifest.permission.RECORD_AUDIO)
    private fun run() {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        var delayMs = INITIAL_RECONNECT_DELAY_MS
        try {
            while (running) {
                val error = try {
                    streamOnce { delayMs = INITIAL_RECONNECT_DELAY_MS }
                    "Connection to the desktop lost"
                } catch (error: IOException) {
                    error.message
                } catch (error: IllegalStateException) {
                    error.message
                }
                if (!running) break
                state.update {
                    StreamState(StreamPhase.RECONNECTING, error = error, muted = it.muted)
                }
                Thread.sleep(delayMs)
                delayMs = minOf(delayMs * 2, MAX_RECONNECT_DELAY_MS)
            }
        } catch (_: InterruptedException) {
            // Requested by stop().
        } finally {
            state.value = StreamState()
        }
    }

    /** Returns when the connection is lost or the streamer is stopped. */
    @RequiresPermission(Manifest.permission.RECORD_AUDIO)
    private fun streamOnce(onConnected: () -> Unit) {
        StreamSession.connect(config, ::onMessage) { running }.use { current ->
            session = current
            try {
                onConnected()
                val recorder = openRecorder()
                try {
                    recorder.startRecording()
                    check(recorder.recordingState == AudioRecord.RECORDSTATE_RECORDING) {
                        "The microphone is not available"
                    }
                    state.update { it.copy(phase = StreamPhase.STREAMING, error = null) }
                    BlockEncoder(config.codec).use { capture(recorder, current, it) }
                } finally {
                    recorder.release()
                }
            } finally {
                session = null
            }
        }
    }

    private fun capture(recorder: AudioRecord, session: StreamSession, encoder: BlockEncoder) {
        val samples = ShortArray(AvyProtocol.FRAMES_PER_BLOCK)
        var peak = 0
        var blocks = 0
        while (running && session.isAlive) {
            var filled = 0
            while (filled < samples.size) {
                val count = recorder.read(samples, filled, samples.size - filled)
                check(count > 0) { "Microphone read failed ($count)" }
                filled += count
            }
            // Silence keeps the stream and its clock alive while muted.
            if (state.value.muted) samples.fill(0)
            encoder.setExpectedLoss(lossPercent)
            session.sendAudio(encoder.codecId, encoder.encode(samples))

            peak = maxOf(peak, samples.maxOf { abs(it.toInt()) })
            blocks += 1
            if (blocks % LEVEL_INTERVAL_BLOCKS == 0) {
                val level = peak / 32_768f
                state.update { it.copy(level = level) }
                peak = 0
            }
        }
    }

    private fun onMessage(message: ServerMessage) {
        when (message) {
            is ServerMessage.Status -> {
                lossPercent = (message.lossPermille + 9) / 10
                state.update { it.copy(lossPermille = message.lossPermille) }
            }
            is ServerMessage.Pads -> state.update { it.copy(pads = message.pads) }
            is ServerMessage.ControlAck -> Unit
        }
    }

    @RequiresPermission(Manifest.permission.RECORD_AUDIO)
    private fun openRecorder(): AudioRecord {
        val minBuffer = AudioRecord.getMinBufferSize(
            AvyProtocol.SAMPLE_RATE_HZ,
            AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
        )
        check(minBuffer > 0) { "This device cannot capture 48 kHz mono audio" }
        val recorder = AudioRecord(
            MediaRecorder.AudioSource.MIC,
            AvyProtocol.SAMPLE_RATE_HZ,
            AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
            maxOf(minBuffer, AvyProtocol.FRAMES_PER_BLOCK * Short.SIZE_BYTES * 4),
        )
        if (recorder.state != AudioRecord.STATE_INITIALIZED) {
            recorder.release()
            error("The microphone could not be opened")
        }
        return recorder
    }

    private companion object {
        const val INITIAL_RECONNECT_DELAY_MS = 500L
        const val MAX_RECONNECT_DELAY_MS = 5_000L
        const val STOP_TIMEOUT_MS = 2_000L
        const val LEVEL_INTERVAL_BLOCKS = 10
    }
}

/** Turns captured blocks into payloads of the selected codec. */
private class BlockEncoder(codec: StreamCodec) : AutoCloseable {
    private val opus = if (codec == StreamCodec.OPUS) OpusEncoder() else null
    private var expectedLoss = 0

    val codecId = if (opus != null) AvyProtocol.CODEC_OPUS else AvyProtocol.CODEC_PCM16

    fun setExpectedLoss(percent: Int) {
        if (percent != expectedLoss) {
            expectedLoss = percent
            opus?.setExpectedLoss(percent)
        }
    }

    fun encode(samples: ShortArray): ByteArray = opus?.encode(samples)
        ?: ByteBuffer.allocate(samples.size * Short.SIZE_BYTES)
            .order(ByteOrder.LITTLE_ENDIAN)
            .also { it.asShortBuffer().put(samples) }
            .array()

    override fun close() {
        opus?.close()
    }
}
