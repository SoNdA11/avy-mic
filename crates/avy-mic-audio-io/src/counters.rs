//! Lock-free runtime counters and diagnostics snapshots.
//!
//! Callbacks only update atomics with relaxed ordering and no allocation;
//! snapshots are approximate because they read fields one at a time while
//! streams are running.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use avy_mic_audio::SampleRate;

use crate::pipeline::{InputCallbackOutcome, OutputCallbackOutcome};

/// Scale of the fixed-point sum-of-squares accumulators (`2^32`).
const Q32: f64 = 4_294_967_296.0;

/// Runtime diagnostics for the capture side of a monitor session.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InputDiagnostics {
    /// Number of capture callbacks executed.
    pub callbacks: u64,
    /// Mono frames received from the device.
    pub captured_frames: u64,
    /// Fixed-size processing blocks completed.
    pub processed_blocks: u64,
    /// Frames pushed into the ring buffer from completed blocks.
    pub pushed_frames: u64,
    /// Frames dropped because the ring buffer was full.
    pub dropped_frames: u64,
    /// Frames with non-finite samples, replaced with silence.
    pub invalid_frames: u64,
    /// Smallest non-empty callback block in frames (0 before the first block).
    pub block_frames_min: u32,
    /// Largest callback block in frames.
    pub block_frames_max: u32,
    /// Peak level of the captured mono signal in dBFS (`-inf` for silence).
    pub peak_dbfs: f32,
    /// RMS level of the captured mono signal in dBFS (`-inf` for silence).
    pub rms_dbfs: f32,
    /// Mean time spent inside the capture callback.
    pub average_callback_time: Duration,
    /// Longest time spent inside a single capture callback.
    pub max_callback_time: Duration,
}

/// Runtime diagnostics for the playback side of a monitor session.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutputDiagnostics {
    /// Number of playback callbacks executed.
    pub callbacks: u64,
    /// Output frames written, including underrun silence.
    pub output_frames: u64,
    /// Output frames filled with buffered audio.
    pub played_frames: u64,
    /// Output frames filled with silence because the ring buffer was empty.
    pub underrun_frames: u64,
    /// Processed block frames clamped to full scale.
    pub clipped_samples: u64,
    /// Smallest non-empty callback block in frames (0 before the first block).
    pub block_frames_min: u32,
    /// Largest callback block in frames.
    pub block_frames_max: u32,
    /// Peak level of the played mono signal in dBFS (`-inf` for silence).
    pub peak_dbfs: f32,
    /// RMS level of the played mono signal in dBFS (`-inf` for silence).
    pub rms_dbfs: f32,
    /// Mean time spent inside the playback callback.
    pub average_callback_time: Duration,
    /// Longest time spent inside a single playback callback.
    pub max_callback_time: Duration,
}

/// Point-in-time diagnostics of a running monitor session.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorSnapshot {
    /// Capture-side diagnostics.
    pub input: InputDiagnostics,
    /// Playback-side diagnostics.
    pub output: OutputDiagnostics,
    /// Estimated mono frames buffered between capture block push and playback.
    pub buffered_frames: u64,
    /// Buffered audio duration derived from `buffered_frames / sample_rate`.
    pub buffered_latency: Duration,
    /// Errors reported by the backend stream error callbacks.
    pub stream_errors: u64,
}

/// Atomics written by the audio callbacks and read by diagnostics snapshots.
#[derive(Debug, Default)]
pub(crate) struct StreamCounters {
    input_callbacks: AtomicU64,
    input_callback_nanos: AtomicU64,
    input_callback_max_nanos: AtomicU64,
    input_block_frames_min: AtomicU64,
    input_block_frames_max: AtomicU64,
    captured_frames: AtomicU64,
    processed_blocks: AtomicU64,
    pushed_frames: AtomicU64,
    dropped_frames: AtomicU64,
    invalid_frames: AtomicU64,
    input_peak_bits: AtomicU32,
    input_sum_squares_q32: AtomicU64,

    output_callbacks: AtomicU64,
    output_callback_nanos: AtomicU64,
    output_callback_max_nanos: AtomicU64,
    output_block_frames_min: AtomicU64,
    output_block_frames_max: AtomicU64,
    output_frames: AtomicU64,
    played_frames: AtomicU64,
    underrun_frames: AtomicU64,
    clipped_samples: AtomicU64,
    output_peak_bits: AtomicU32,
    output_sum_squares_q32: AtomicU64,

    stream_errors: AtomicU64,
}

impl StreamCounters {
    /// Records one capture callback. Called from the real-time capture thread.
    pub(crate) fn record_input(&self, outcome: &InputCallbackOutcome, elapsed: Duration) {
        let nanos = duration_nanos(elapsed);
        self.input_callbacks.fetch_add(1, Relaxed);
        self.input_callback_nanos.fetch_add(nanos, Relaxed);
        self.input_callback_max_nanos.fetch_max(nanos, Relaxed);
        if outcome.captured_frames > 0 {
            record_min(&self.input_block_frames_min, outcome.captured_frames);
            self.input_block_frames_max
                .fetch_max(outcome.captured_frames, Relaxed);
        }
        self.captured_frames
            .fetch_add(outcome.captured_frames, Relaxed);
        self.processed_blocks
            .fetch_add(outcome.processed_blocks, Relaxed);
        self.pushed_frames.fetch_add(outcome.pushed_frames, Relaxed);
        self.dropped_frames
            .fetch_add(outcome.dropped_frames, Relaxed);
        self.invalid_frames
            .fetch_add(outcome.invalid_frames, Relaxed);
        self.clipped_samples
            .fetch_add(outcome.clipped_samples, Relaxed);
        if outcome.peak > 0.0 {
            self.input_peak_bits
                .fetch_max(outcome.peak.to_bits(), Relaxed);
        }
        self.input_sum_squares_q32
            .fetch_add(to_q32(outcome.sum_squares), Relaxed);
    }

    /// Records one playback callback. Called from the real-time playback thread.
    pub(crate) fn record_output(&self, outcome: &OutputCallbackOutcome, elapsed: Duration) {
        let nanos = duration_nanos(elapsed);
        self.output_callbacks.fetch_add(1, Relaxed);
        self.output_callback_nanos.fetch_add(nanos, Relaxed);
        self.output_callback_max_nanos.fetch_max(nanos, Relaxed);
        if outcome.frames > 0 {
            record_min(&self.output_block_frames_min, outcome.frames);
            self.output_block_frames_max
                .fetch_max(outcome.frames, Relaxed);
        }
        self.output_frames.fetch_add(outcome.frames, Relaxed);
        self.played_frames.fetch_add(outcome.played, Relaxed);
        self.underrun_frames.fetch_add(outcome.underrun, Relaxed);
        if outcome.peak > 0.0 {
            self.output_peak_bits
                .fetch_max(outcome.peak.to_bits(), Relaxed);
        }
        self.output_sum_squares_q32
            .fetch_add(to_q32(outcome.sum_squares), Relaxed);
    }

    /// Adds frames pushed by an external producer such as the network
    /// receiver. Called from the non-real-time network thread.
    pub(crate) fn record_network_push(&self, pushed_frames: u64, dropped_frames: u64) {
        self.pushed_frames.fetch_add(pushed_frames, Relaxed);
        self.dropped_frames.fetch_add(dropped_frames, Relaxed);
    }

    /// Records one backend stream error. Called from the error callback thread.
    pub(crate) fn record_stream_error(&self) {
        self.stream_errors.fetch_add(1, Relaxed);
    }

    /// Builds a diagnostics snapshot. Called from any non-real-time thread.
    pub(crate) fn snapshot(
        &self,
        prefill_frames: u64,
        capacity_frames: u64,
        sample_rate: SampleRate,
    ) -> MonitorSnapshot {
        let pushed = self.pushed_frames.load(Relaxed);
        let played = self.played_frames.load(Relaxed);
        let buffered_frames = prefill_frames
            .saturating_add(pushed)
            .saturating_sub(played)
            .min(capacity_frames);
        let buffered_latency =
            Duration::from_secs_f64(buffered_frames as f64 / f64::from(sample_rate.get()));

        let input_callbacks = self.input_callbacks.load(Relaxed);
        let captured_frames = self.captured_frames.load(Relaxed);
        let input_peak = f32::from_bits(self.input_peak_bits.load(Relaxed));
        let input_rms = rms_from_q32(self.input_sum_squares_q32.load(Relaxed), captured_frames);
        let output_callbacks = self.output_callbacks.load(Relaxed);
        let output_frames = self.output_frames.load(Relaxed);
        let output_peak = f32::from_bits(self.output_peak_bits.load(Relaxed));
        let output_rms = rms_from_q32(self.output_sum_squares_q32.load(Relaxed), output_frames);

        MonitorSnapshot {
            input: InputDiagnostics {
                callbacks: input_callbacks,
                captured_frames,
                processed_blocks: self.processed_blocks.load(Relaxed),
                pushed_frames: pushed,
                dropped_frames: self.dropped_frames.load(Relaxed),
                invalid_frames: self.invalid_frames.load(Relaxed),
                block_frames_min: u32_from_u64(self.input_block_frames_min.load(Relaxed)),
                block_frames_max: u32_from_u64(self.input_block_frames_max.load(Relaxed)),
                peak_dbfs: linear_to_dbfs(input_peak),
                rms_dbfs: linear_to_dbfs(input_rms),
                average_callback_time: average_duration(
                    self.input_callback_nanos.load(Relaxed),
                    input_callbacks,
                ),
                max_callback_time: Duration::from_nanos(
                    self.input_callback_max_nanos.load(Relaxed),
                ),
            },
            output: OutputDiagnostics {
                callbacks: output_callbacks,
                output_frames,
                played_frames: played,
                underrun_frames: self.underrun_frames.load(Relaxed),
                clipped_samples: self.clipped_samples.load(Relaxed),
                block_frames_min: u32_from_u64(self.output_block_frames_min.load(Relaxed)),
                block_frames_max: u32_from_u64(self.output_block_frames_max.load(Relaxed)),
                peak_dbfs: linear_to_dbfs(output_peak),
                rms_dbfs: linear_to_dbfs(output_rms),
                average_callback_time: average_duration(
                    self.output_callback_nanos.load(Relaxed),
                    output_callbacks,
                ),
                max_callback_time: Duration::from_nanos(
                    self.output_callback_max_nanos.load(Relaxed),
                ),
            },
            buffered_frames,
            buffered_latency,
            stream_errors: self.stream_errors.load(Relaxed),
        }
    }
}

/// Stores `value` in `slot` when the slot is unset (0) or larger than `value`.
fn record_min(slot: &AtomicU64, value: u64) {
    let mut current = slot.load(Relaxed);
    while current == 0 || value < current {
        match slot.compare_exchange_weak(current, value, Relaxed, Relaxed) {
            Ok(_) => break,
            Err(actual) => current = actual,
        }
    }
}

fn duration_nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

fn to_q32(sum_squares: f64) -> u64 {
    if sum_squares > 0.0 {
        (sum_squares * Q32) as u64
    } else {
        0
    }
}

fn rms_from_q32(sum_squares_q32: u64, frames: u64) -> f32 {
    if frames == 0 {
        return 0.0;
    }
    let mean_square = (sum_squares_q32 as f64 / Q32) / frames as f64;
    mean_square.sqrt() as f32
}

fn linear_to_dbfs(linear: f32) -> f32 {
    if linear > 0.0 {
        20.0 * linear.log10()
    } else {
        f32::NEG_INFINITY
    }
}

fn average_duration(total_nanos: u64, callbacks: u64) -> Duration {
    if callbacks == 0 {
        Duration::ZERO
    } else {
        Duration::from_nanos(total_nanos / callbacks)
    }
}

fn u32_from_u64(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f32, expected: f32) -> bool {
        (actual - expected).abs() < 1e-3
    }

    #[test]
    fn empty_snapshot_reports_silence_and_prefill() {
        let counters = StreamCounters::default();
        let snapshot = counters.snapshot(960, 3_840, SampleRate::HZ_48K);

        assert_eq!(snapshot.input.callbacks, 0);
        assert_eq!(snapshot.input.processed_blocks, 0);
        assert_eq!(snapshot.input.block_frames_min, 0);
        assert_eq!(snapshot.input.block_frames_max, 0);
        assert_eq!(snapshot.input.peak_dbfs, f32::NEG_INFINITY);
        assert_eq!(snapshot.input.rms_dbfs, f32::NEG_INFINITY);
        assert_eq!(snapshot.input.average_callback_time, Duration::ZERO);
        assert_eq!(snapshot.output.underrun_frames, 0);
        assert_eq!(snapshot.buffered_frames, 960);
        assert_eq!(snapshot.buffered_latency, Duration::from_millis(20));
        assert_eq!(snapshot.stream_errors, 0);
    }

    #[test]
    fn snapshot_aggregates_levels_buffering_and_callback_times() {
        let counters = StreamCounters::default();
        let input = InputCallbackOutcome {
            captured_frames: 6,
            processed_blocks: 1,
            pushed_frames: 4,
            dropped_frames: 2,
            invalid_frames: 0,
            clipped_samples: 1,
            peak: 0.5,
            // Mean square 0.25 over four captured frames would be 0.5 RMS, but
            // the accumulated sum of squares is 1.0 over six frames.
            sum_squares: 1.5,
        };
        let output = OutputCallbackOutcome {
            frames: 5,
            played: 3,
            underrun: 2,
            peak: 0.5,
            sum_squares: 0.75,
        };
        counters.record_input(&input, Duration::from_micros(10));
        counters.record_output(&output, Duration::from_micros(20));
        counters.record_stream_error();

        let snapshot = counters.snapshot(2, 100, SampleRate::HZ_48K);

        assert_eq!(snapshot.input.callbacks, 1);
        assert_eq!(snapshot.input.captured_frames, 6);
        assert_eq!(snapshot.input.processed_blocks, 1);
        assert_eq!(snapshot.input.pushed_frames, 4);
        assert_eq!(snapshot.input.dropped_frames, 2);
        assert_eq!(snapshot.input.block_frames_min, 6);
        assert_eq!(snapshot.input.block_frames_max, 6);
        assert!(approx(snapshot.input.peak_dbfs, -6.021));
        assert!(approx(
            snapshot.input.rms_dbfs,
            20.0 * (1.5_f32 / 6.0).sqrt().log10()
        ));
        assert_eq!(
            snapshot.input.average_callback_time,
            Duration::from_micros(10)
        );
        assert_eq!(snapshot.input.max_callback_time, Duration::from_micros(10));

        assert_eq!(snapshot.output.callbacks, 1);
        assert_eq!(snapshot.output.output_frames, 5);
        assert_eq!(snapshot.output.played_frames, 3);
        assert_eq!(snapshot.output.underrun_frames, 2);
        assert_eq!(snapshot.output.clipped_samples, 1);
        assert_eq!(snapshot.output.block_frames_min, 5);
        assert_eq!(snapshot.output.block_frames_max, 5);
        assert!(approx(snapshot.output.peak_dbfs, -6.021));
        assert!(approx(
            snapshot.output.rms_dbfs,
            20.0 * (0.75_f32 / 5.0).sqrt().log10()
        ));
        assert_eq!(
            snapshot.output.average_callback_time,
            Duration::from_micros(20)
        );
        assert_eq!(snapshot.output.max_callback_time, Duration::from_micros(20));

        // buffered = prefill(2) + pushed(4) - played(3) = 3.
        assert_eq!(snapshot.buffered_frames, 3);
        assert_eq!(snapshot.stream_errors, 1);
    }

    #[test]
    fn buffered_frames_saturate_and_respect_capacity() {
        let counters = StreamCounters::default();
        let output = OutputCallbackOutcome {
            frames: 10,
            played: 9,
            underrun: 1,
            peak: 0.0,
            sum_squares: 0.0,
        };
        counters.record_output(&output, Duration::ZERO);
        let underflow = counters.snapshot(2, 100, SampleRate::HZ_48K);
        assert_eq!(underflow.buffered_frames, 0);

        let counters = StreamCounters::default();
        let input = InputCallbackOutcome {
            captured_frames: 500,
            processed_blocks: 50,
            pushed_frames: 500,
            ..InputCallbackOutcome::default()
        };
        counters.record_input(&input, Duration::ZERO);
        let clamped = counters.snapshot(10, 100, SampleRate::HZ_48K);
        assert_eq!(clamped.buffered_frames, 100);
    }
}
