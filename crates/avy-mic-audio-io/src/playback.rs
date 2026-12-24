//! Playback-only output session fed by an external producer such as a network
//! receiver.
//!
//! The output callback is identical to the local monitor playback path: it pops
//! one mono frame per output frame, duplicates it across channels and counts
//! underruns without allocating or blocking.

use std::sync::Arc;

use avy_mic_audio::{MAX_FRAMES_PER_BLOCK, MIN_FRAMES_PER_BLOCK, SampleRate};
use cpal::Stream;
use cpal::traits::StreamTrait;
use crossbeam_queue::ArrayQueue;

use crate::counters::{MonitorSnapshot, StreamCounters};
use crate::device::StreamDirection;
use crate::error::AudioIoError;
use crate::monitor::{
    DeviceSelection, build_output_stream, device_id_or_fallback, device_name, resolve_device,
    resolve_host_for, select_stream_config,
};

/// Device selection and buffering parameters for a playback-only session.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackConfig {
    /// Host name, for example `pipewire` or `alsa`. When absent, the host of the
    /// explicit output identifier is used, otherwise the platform default host.
    pub host: Option<String>,
    /// Playback device.
    pub output: DeviceSelection,
    /// Engine sample rate; the device must support it.
    pub sample_rate: SampleRate,
    /// Frames per processing block and requested device buffer size.
    pub frames_per_block: u32,
    /// Ring buffer capacity in blocks.
    pub ring_blocks: u32,
    /// Blocks of silence pushed before the stream starts.
    pub prefill_blocks: u32,
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self {
            host: None,
            output: DeviceSelection::Default,
            sample_rate: SampleRate::HZ_48K,
            frames_per_block: 480,
            ring_blocks: 8,
            prefill_blocks: 2,
        }
    }
}

impl PlaybackConfig {
    /// Checks parameters that do not depend on the backend.
    pub(crate) fn validate(&self) -> Result<(), AudioIoError> {
        let frames = self.frames_per_block;
        if !(MIN_FRAMES_PER_BLOCK..=MAX_FRAMES_PER_BLOCK).contains(&frames) {
            return Err(AudioIoError::InvalidFramesPerBlock {
                value: frames,
                min: MIN_FRAMES_PER_BLOCK,
                max: MAX_FRAMES_PER_BLOCK,
            });
        }
        if self.ring_blocks < 2
            || self.prefill_blocks == 0
            || self.prefill_blocks >= self.ring_blocks
        {
            return Err(AudioIoError::InvalidRingConfig {
                ring_blocks: self.ring_blocks,
                prefill_blocks: self.prefill_blocks,
            });
        }
        Ok(())
    }
}

/// Backend format and buffering chosen for a running playback session.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackInfo {
    /// Selected host.
    pub host: String,
    /// Playback device identifier.
    pub output_device: String,
    /// Playback device display name.
    pub output_device_name: String,
    /// Playback channel count.
    pub output_channels: u16,
    /// Playback sample format label.
    pub output_sample_format: String,
    /// Engine sample rate.
    pub sample_rate: SampleRate,
    /// Frames per engine block.
    pub frames_per_block: u32,
    /// Actual queue capacity in mono frames.
    pub ring_capacity_frames: u64,
    /// Silence pushed into the queue before playback starts, in frames.
    pub prefill_frames: u64,
}

/// Handle used by a non-real-time producer to push mono blocks into a
/// [`PlaybackSession`] ring buffer.
#[derive(Clone)]
pub struct PlaybackProducer {
    queue: Arc<ArrayQueue<f32>>,
    counters: Arc<StreamCounters>,
    capacity_frames: u64,
}

impl PlaybackProducer {
    /// Ring buffer capacity in mono frames.
    pub fn capacity_frames(&self) -> u64 {
        self.capacity_frames
    }

    /// Frames currently queued for playback.
    pub fn queued_frames(&self) -> u64 {
        self.queue.len() as u64
    }

    /// Clamps and pushes samples into the queue, returning how many frames were
    /// accepted. Non-finite samples become silence. Frames that do not fit are
    /// counted as dropped in the session snapshot.
    pub fn push_block(&self, samples: &[f32]) -> usize {
        let mut pushed = 0_usize;
        for &sample in samples {
            let value = if sample.is_finite() {
                sample.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            if self.queue.push(value).is_err() {
                break;
            }
            pushed += 1;
        }
        let dropped = samples.len() - pushed;
        self.counters
            .record_network_push(pushed as u64, dropped as u64);
        pushed
    }
}

/// A running playback-only session. Dropping it stops and releases the stream.
pub struct PlaybackSession {
    info: PlaybackInfo,
    counters: Arc<StreamCounters>,
    producer: PlaybackProducer,
    _output_stream: Stream,
}

impl PlaybackSession {
    /// Opens the selected host and output device, prefills the ring buffer and
    /// starts playback.
    ///
    /// # Errors
    /// Returns [`AudioIoError`] when configuration validation fails, the host
    /// or device is unavailable, the device cannot operate at the engine sample
    /// rate with the requested fixed block size, or the stream cannot be built
    /// or started.
    pub fn start(config: PlaybackConfig) -> Result<Self, AudioIoError> {
        config.validate()?;

        let (host, host_id) = resolve_host_for(config.host.as_deref(), &[&config.output])?;
        let output_device =
            resolve_device(&host, host_id, &config.output, StreamDirection::Output)?;
        let output_selection = select_stream_config(
            &output_device,
            StreamDirection::Output,
            config.sample_rate.get(),
            config.frames_per_block,
        )?;

        let requested_capacity = config
            .frames_per_block
            .checked_mul(config.ring_blocks)
            .and_then(|frames| usize::try_from(frames).ok())
            .ok_or(AudioIoError::RingCapacityOverflow {
                blocks: config.ring_blocks,
                frames_per_block: config.frames_per_block,
            })?;
        let requested_prefill = config
            .frames_per_block
            .checked_mul(config.prefill_blocks)
            .unwrap_or(0);
        let queue = Arc::new(ArrayQueue::<f32>::new(requested_capacity));
        let ring_capacity_frames = queue.capacity() as u64;
        let mut prefill_frames = 0_u64;
        for _ in 0..requested_prefill {
            if queue.push(0.0).is_err() {
                break;
            }
            prefill_frames += 1;
        }

        let counters = Arc::new(StreamCounters::default());
        let output_stream = build_output_stream(
            &output_device,
            &output_selection,
            Arc::clone(&queue),
            Arc::clone(&counters),
        )?;
        output_stream
            .play()
            .map_err(|source| AudioIoError::StreamPlay {
                device: crate::monitor::device_label(&output_device, &config.output),
                direction: StreamDirection::Output,
                source,
            })?;

        let info = PlaybackInfo {
            host: crate::device::host_name(host_id),
            output_device: device_id_or_fallback(&output_device),
            output_device_name: device_name(&output_device),
            output_channels: output_selection.channels,
            output_sample_format: output_selection.sample_format.to_string(),
            sample_rate: config.sample_rate,
            frames_per_block: config.frames_per_block,
            ring_capacity_frames,
            prefill_frames,
        };
        let producer = PlaybackProducer {
            queue,
            counters: Arc::clone(&counters),
            capacity_frames: ring_capacity_frames,
        };

        Ok(Self {
            info,
            counters,
            producer,
            _output_stream: output_stream,
        })
    }

    /// Returns the format and buffering chosen for the session.
    pub fn info(&self) -> &PlaybackInfo {
        &self.info
    }

    /// Returns a producer handle for pushing audio blocks into the session.
    pub fn producer(&self) -> PlaybackProducer {
        self.producer.clone()
    }

    /// Returns a point-in-time diagnostics snapshot. Capture counters remain
    /// zero because there is no local input stream; pushed/dropped frame totals
    /// come from [`PlaybackProducer`].
    pub fn snapshot(&self) -> MonitorSnapshot {
        self.counters.snapshot(
            self.info.prefill_frames,
            self.info.ring_capacity_frames,
            self.info.sample_rate,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        assert!(PlaybackConfig::default().validate().is_ok());
    }

    #[test]
    fn rejects_invalid_frames_and_ring_config() {
        let config = PlaybackConfig {
            frames_per_block: MIN_FRAMES_PER_BLOCK - 1,
            ..PlaybackConfig::default()
        };
        assert!(matches!(
            config.validate(),
            Err(AudioIoError::InvalidFramesPerBlock { .. })
        ));

        for (ring_blocks, prefill_blocks) in [(1, 1), (4, 0), (4, 4)] {
            let config = PlaybackConfig {
                ring_blocks,
                prefill_blocks,
                ..PlaybackConfig::default()
            };
            assert!(matches!(
                config.validate(),
                Err(AudioIoError::InvalidRingConfig { .. })
            ));
        }
    }

    #[test]
    fn producer_pushes_clamped_frames_and_counts_drops() {
        let queue = Arc::new(ArrayQueue::<f32>::new(2));
        let counters = Arc::new(StreamCounters::default());
        let producer = PlaybackProducer {
            queue: Arc::clone(&queue),
            counters: Arc::clone(&counters),
            capacity_frames: 2,
        };
        let pushed = producer.push_block(&[0.5, f32::NAN, 2.0]);
        assert_eq!(pushed, 2);
        assert_eq!(producer.queued_frames(), 2);
        let snapshot = counters.snapshot(0, 2, SampleRate::HZ_48K);
        assert_eq!(snapshot.input.pushed_frames, 2);
        assert_eq!(snapshot.input.dropped_frames, 1);
        assert!((queue.pop().unwrap() - 0.5).abs() < 1e-6);
        assert_eq!(queue.pop().unwrap(), 0.0);
    }
}
