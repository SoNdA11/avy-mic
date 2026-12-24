package com.avymic.app

import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Handler
import android.os.Looper
import java.io.IOException
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.SocketTimeoutException
import java.util.Locale

/**
 * Captures mono 48 kHz PCM16 from the Android microphone, encrypts fixed 480-frame
 * blocks with protocol v1 and sends them to the desktop receiver.
 *
 * The token and derived keys live only in memory and are never persisted or logged.
 * Streaming runs while the activity is in the foreground; background capture is not
 * implemented in this proof of concept.
 */
class MicStreamer(
    private val host: String,
    private val port: Int,
    tokenHex: String,
    private val onStatus: (String) -> Unit,
) {
    private val token: ByteArray = AvyProtocol.parseToken(tokenHex)
    private val mainHandler = Handler(Looper.getMainLooper())

    @Volatile
    private var running = false

    @Volatile
    private var socket: DatagramSocket? = null

    @Volatile
    private var record: AudioRecord? = null

    private var thread: Thread? = null

    init {
        require(host.isNotBlank()) { "desktop host must not be blank" }
        require(port in 1..65535) { "port must be between 1 and 65535" }
    }

    fun start() {
        check(!running) { "streamer already running" }
        running = true
        val worker = Thread({ runStream() }, "avy-mic-stream")
        thread = worker
        worker.start()
    }

    fun stop() {
        running = false
        socket?.close()
    }

    private fun postStatus(message: String) {
        mainHandler.post { onStatus(message) }
    }

    private fun runStream() {
        var errorMessage: String? = null
        try {
            if (!running) return
            val remote = InetAddress.getByName(host)
            postStatus("Connecting to ${remote.hostAddress}:$port...")
            val udp = DatagramSocket()
            socket = udp
            udp.connect(remote, port)
            val mediaKey = performHandshake(udp, token)
            udp.soTimeout = 0
            captureAndSend(udp, mediaKey)
        } catch (error: Exception) {
            if (running) {
                errorMessage = error.message ?: error.javaClass.simpleName
            }
        } finally {
            running = false
            socket?.close()
            socket = null
            if (errorMessage != null) {
                postStatus("Error: $errorMessage")
            } else {
                postStatus("Stopped")
            }
        }
    }

    private fun performHandshake(udp: DatagramSocket, token: ByteArray): ByteArray {
        val handshake = AvyProtocol.ClientHandshake(token)
        val hello = handshake.helloPacket()
        val receiveBuffer = ByteArray(2048)
        val deadlineNanos = System.nanoTime() + HANDSHAKE_TIMEOUT_NANOS
        var lastError: String? = null

        while (running) {
            val now = System.nanoTime()
            if (now >= deadlineNanos) break
            udp.send(DatagramPacket(hello, hello.size))
            val attemptEnd = minOf(now + HANDSHAKE_RETRY_NANOS, deadlineNanos)
            while (running) {
                val remaining = attemptEnd - System.nanoTime()
                if (remaining <= 0L) break
                udp.soTimeout = ((remaining + 999_999L) / 1_000_000L).coerceAtLeast(1L).toInt()
                val packet = DatagramPacket(receiveBuffer, receiveBuffer.size)
                try {
                    udp.receive(packet)
                    return handshake.accept(receiveBuffer, packet.length)
                } catch (_: SocketTimeoutException) {
                    break
                } catch (error: AvyProtocolException) {
                    lastError = error.message
                }
            }
        }

        if (!running) {
            throw InterruptedException("stream stopped during handshake")
        }
        throw AvyProtocolException(lastError ?: "handshake timed out")
    }

    private fun captureAndSend(udp: DatagramSocket, mediaKey: ByteArray) {
        val minBuffer = AudioRecord.getMinBufferSize(
            AvyProtocol.SAMPLE_RATE_HZ,
            AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
        )
        if (minBuffer <= 0) {
            throw IllegalStateException("device does not support 48 kHz mono PCM16 capture")
        }
        val bufferBytes = maxOf(minBuffer, AvyProtocol.PCM_BLOCK_BYTES * 4)
        val recorder = AudioRecord(
            MediaRecorder.AudioSource.MIC,
            AvyProtocol.SAMPLE_RATE_HZ,
            AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
            bufferBytes,
        )
        if (recorder.state != AudioRecord.STATE_INITIALIZED) {
            recorder.release()
            throw IllegalStateException("failed to initialize AudioRecord at 48 kHz mono PCM16")
        }
        record = recorder
        try {
            val sealer = AvyProtocol.AudioSealer(mediaKey)
            val pcm = ByteArray(AvyProtocol.PCM_BLOCK_BYTES)
            val samples = ShortArray(AvyProtocol.FRAMES_PER_BLOCK)
            recorder.startRecording()
            if (recorder.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
                throw IllegalStateException("AudioRecord failed to start")
            }
            postStatus("Streaming")
            var sequence = 1L
            var blocks = 0L
            val started = System.nanoTime()
            var lastStats = started

            while (running) {
                var filled = 0
                while (filled < AvyProtocol.FRAMES_PER_BLOCK && running) {
                    val count = recorder.read(
                        samples,
                        filled,
                        AvyProtocol.FRAMES_PER_BLOCK - filled,
                        AudioRecord.READ_BLOCKING,
                    )
                    if (count < 0) {
                        throw IllegalStateException("AudioRecord read failed ($count)")
                    }
                    if (count > 0) {
                        filled += count
                    }
                }
                if (!running) break

                for (index in 0 until AvyProtocol.FRAMES_PER_BLOCK) {
                    val value = samples[index].toInt()
                    pcm[index * 2] = (value and 0xFF).toByte()
                    pcm[index * 2 + 1] = ((value shr 8) and 0xFF).toByte()
                }
                val packet = sealer.seal(sequence, pcm)
                try {
                    udp.send(DatagramPacket(packet, packet.size))
                } catch (error: IOException) {
                    if (!running) break
                    throw error
                }
                sequence += 1
                blocks += 1

                val now = System.nanoTime()
                if (now - lastStats >= STATS_INTERVAL_NANOS) {
                    val seconds = (now - started) / 1_000_000_000.0
                    postStatus(
                        String.format(
                            Locale.US,
                            "Streaming · %.1f s · %d blocks · seq %d",
                            seconds,
                            blocks,
                            sequence - 1,
                        ),
                    )
                    lastStats = now
                }
            }
        } finally {
            try {
                if (recorder.recordingState == AudioRecord.RECORDSTATE_RECORDING) {
                    recorder.stop()
                }
            } catch (_: Exception) {
                // Recorder teardown errors are ignored while stopping.
            }
            recorder.release()
            if (record === recorder) {
                record = null
            }
        }
    }

    private companion object {
        const val HANDSHAKE_TIMEOUT_NANOS = 3_000_000_000L
        const val HANDSHAKE_RETRY_NANOS = 200_000_000L
        const val STATS_INTERVAL_NANOS = 500_000_000L
    }
}
