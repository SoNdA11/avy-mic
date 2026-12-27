package com.avymic.app

/**
 * Opus encoder for consecutive 10 ms mono blocks with in-band FEC.
 *
 * Instances are confined to the capture thread and must be closed.
 */
class OpusEncoder(bitrate: Int = DEFAULT_BITRATE) : AutoCloseable {
    private var handle = nativeCreate(AvyProtocol.SAMPLE_RATE_HZ, bitrate)
    private val output = ByteArray(MAX_PACKET_BYTES)

    init {
        check(handle != 0L) { "failed to create the Opus encoder" }
        setExpectedLoss(0)
    }

    /** Adapts the FEC strength to the loss reported by the desktop. */
    fun setExpectedLoss(percent: Int) {
        nativeSetExpectedLoss(handle, percent.coerceIn(MIN_EXPECTED_LOSS_PERCENT, 50))
    }

    fun encode(samples: ShortArray): ByteArray {
        val length = nativeEncode(handle, samples, AvyProtocol.FRAMES_PER_BLOCK, output)
        check(length > 0) { "Opus encoding failed ($length)" }
        return output.copyOf(length)
    }

    override fun close() {
        if (handle != 0L) {
            nativeDestroy(handle)
            handle = 0L
        }
    }

    private companion object {
        const val DEFAULT_BITRATE = 48_000
        const val MIN_EXPECTED_LOSS_PERCENT = 10
        const val MAX_PACKET_BYTES = 500

        init {
            System.loadLibrary("avymic")
        }

        @JvmStatic
        external fun nativeCreate(rate: Int, bitrate: Int): Long

        @JvmStatic
        external fun nativeSetExpectedLoss(handle: Long, percent: Int): Int

        @JvmStatic
        external fun nativeEncode(
            handle: Long,
            samples: ShortArray,
            frames: Int,
            output: ByteArray,
        ): Int

        @JvmStatic
        external fun nativeDestroy(handle: Long)
    }
}
