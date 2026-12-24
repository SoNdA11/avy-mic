//! Local microphone-to-playback monitor session.
//!
//! Capture and playback run on the backend audio threads. Both callbacks only
//! touch preallocated buffers, a bounded lock-free queue and relaxed atomics.

use std::sync::Arc;
use std::time::Instant;

use avy_mic_audio::{MAX_FRAMES_PER_BLOCK, MIN_FRAMES_PER_BLOCK, SampleRate};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    BufferSize, Device, FromSample, Host, HostId, SampleFormat, SizedSample, Stream, StreamConfig,
    SupportedBufferSize,
};
use crossbeam_queue::ArrayQueue;

use crate::counters::{MonitorSnapshot, StreamCounters};
use crate::device::{
    StreamDirection, host_name, open_default_host, open_host, parse_device_id, parse_host_id,
};
use crate::error::AudioIoError;
use crate::pipeline::{
    CaptureProcessor, InputCallbackOutcome, OutputCallbackOutcome, process_output_block,
};

/// Device selection for one direction of a monitor session.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DeviceSelection {
    /// Use the host default device for the direction.
    #[default]
    Default,
    /// Use the device with this `<host>:<device>` identifier.
    Id(String),
}

impl DeviceSelection {
    /// Selects an explicit device identifier.
    pub fn id(id: impl Into<String>) -> Self {
        Self::Id(id.into())
    }
}

/// Parameters of a local monitor session.
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorConfig {
    /// Host name, for example `pipewire` or `alsa`. When absent, the host of an
    /// explicit device identifier is used, otherwise the platform default host.
    pub host: Option<String>,
    /// Capture device.
    pub input: DeviceSelection,
    /// Playback device.
    pub output: DeviceSelection,
    /// Engine sample rate; both devices must support it.
    pub sample_rate: SampleRate,
    /// Frames per processing block and requested device buffer size.
    pub frames_per_block: u32,
    /// Ring buffer capacity in blocks.
    pub ring_blocks: u32,
    /// Blocks of silence pushed before streams start, absorbing scheduling jitter.
    pub prefill_blocks: u32,
    /// Linear output gain applied after capture.
    pub gain: f32,
}

impl Default for MonitorConfig {
    fn default() -> Self {
        Self {
            host: None,
            input: DeviceSelection::Default,
            output: DeviceSelection::Default,
            sample_rate: SampleRate::HZ_48K,
            frames_per_block: 480,
            ring_blocks: 8,
            prefill_blocks: 2,
            gain: 1.0,
        }
    }
}

impl MonitorConfig {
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
        if !self.gain.is_finite() || self.gain < 0.0 {
            return Err(AudioIoError::InvalidGain { value: self.gain });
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

/// Backend formats and buffering chosen for a running monitor session.
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorInfo {
    /// Selected host.
    pub host: String,
    /// Capture device identifier.
    pub input_device: String,
    /// Capture device display name.
    pub input_device_name: String,
    /// Capture channel count.
    pub input_channels: u16,
    /// Capture sample format label.
    pub input_sample_format: String,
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
    /// Requested frames per device block.
    pub frames_per_block: u32,
    /// Actual queue capacity in mono frames.
    pub ring_capacity_frames: u64,
    /// Silence pushed into the queue before playback starts, in frames.
    pub prefill_frames: u64,
    /// Linear output gain.
    pub gain: f32,
}

/// A running capture-to-playback session. Dropping it stops and releases both streams.
pub struct MonitorSession {
    info: MonitorInfo,
    counters: Arc<StreamCounters>,
    _input_stream: Stream,
    _output_stream: Stream,
}

impl MonitorSession {
    /// Opens the selected host and devices and starts both streams.
    ///
    /// # Errors
    /// Returns [`AudioIoError`] when configuration validation fails, the host or
    /// device is unavailable, the device cannot operate at the engine sample rate
    /// with the requested fixed block size, or a stream cannot be built or started.
    pub fn start(config: MonitorConfig) -> Result<Self, AudioIoError> {
        config.validate()?;

        let (host, host_id) = resolve_host(&config)?;
        let host_label = host_name(host_id);
        let input_device = resolve_device(&host, host_id, &config.input, StreamDirection::Input)?;
        let output_device =
            resolve_device(&host, host_id, &config.output, StreamDirection::Output)?;

        let input_selection = select_stream_config(
            &input_device,
            StreamDirection::Input,
            config.sample_rate.get(),
            config.frames_per_block,
        )?;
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

        let input_stream = build_input_stream(
            &input_device,
            &input_selection,
            Arc::clone(&queue),
            config.frames_per_block,
            config.gain,
            Arc::clone(&counters),
        )?;
        let output_stream = build_output_stream(
            &output_device,
            &output_selection,
            queue,
            Arc::clone(&counters),
        )?;

        input_stream
            .play()
            .map_err(|source| AudioIoError::StreamPlay {
                device: device_label(&input_device, &config.input),
                direction: StreamDirection::Input,
                source,
            })?;
        output_stream
            .play()
            .map_err(|source| AudioIoError::StreamPlay {
                device: device_label(&output_device, &config.output),
                direction: StreamDirection::Output,
                source,
            })?;

        let info = MonitorInfo {
            host: host_label,
            input_device: device_id_or_fallback(&input_device),
            input_device_name: device_name(&input_device),
            input_channels: input_selection.channels,
            input_sample_format: input_selection.sample_format.to_string(),
            output_device: device_id_or_fallback(&output_device),
            output_device_name: device_name(&output_device),
            output_channels: output_selection.channels,
            output_sample_format: output_selection.sample_format.to_string(),
            sample_rate: config.sample_rate,
            frames_per_block: config.frames_per_block,
            ring_capacity_frames,
            prefill_frames,
            gain: config.gain,
        };

        Ok(Self {
            info,
            counters,
            _input_stream: input_stream,
            _output_stream: output_stream,
        })
    }

    /// Returns the formats and buffering chosen for the session.
    pub fn info(&self) -> &MonitorInfo {
        &self.info
    }

    /// Returns a point-in-time diagnostics snapshot.
    pub fn snapshot(&self) -> MonitorSnapshot {
        self.counters.snapshot(
            self.info.prefill_frames,
            self.info.ring_capacity_frames,
            self.info.sample_rate,
        )
    }
}

pub(crate) struct SelectedStreamConfig {
    pub(crate) config: StreamConfig,
    pub(crate) channels: u16,
    pub(crate) sample_format: SampleFormat,
}

pub(crate) fn resolve_host_for(
    host: Option<&str>,
    selections: &[&DeviceSelection],
) -> Result<(Host, HostId), AudioIoError> {
    if let Some(name) = host {
        let id = parse_host_id(name)?;
        let host = open_host(id)?;
        return Ok((host, id));
    }

    let mut explicit_hosts = Vec::new();
    for selection in selections {
        if let DeviceSelection::Id(raw) = selection {
            explicit_hosts.push(parse_device_id(raw)?.host());
        }
    }
    let host_id = match explicit_hosts.split_first() {
        Some((first, rest)) if rest.iter().all(|host| host == first) => *first,
        Some(_) => {
            return Err(AudioIoError::DeviceHostMismatch {
                input: selection_label(selections[0]),
                output: selection_label(selections[1]),
            });
        }
        None => open_default_host().id(),
    };
    let host = open_host(host_id)?;
    Ok((host, host_id))
}

fn resolve_host(config: &MonitorConfig) -> Result<(Host, HostId), AudioIoError> {
    resolve_host_for(config.host.as_deref(), &[&config.input, &config.output])
}

pub(crate) fn resolve_device(
    host: &Host,
    host_id: HostId,
    selection: &DeviceSelection,
    direction: StreamDirection,
) -> Result<Device, AudioIoError> {
    match selection {
        DeviceSelection::Default => {
            let device = match direction {
                StreamDirection::Input => host.default_input_device(),
                StreamDirection::Output => host.default_output_device(),
            };
            device.ok_or_else(|| AudioIoError::DefaultDeviceMissing {
                host: host_name(host_id),
                direction,
            })
        }
        DeviceSelection::Id(raw) => {
            let id = parse_device_id(raw)?;
            if id.host() != host_id {
                return Err(AudioIoError::HostMismatch {
                    requested_host: host_name(host_id),
                    device_host: host_name(id.host()),
                });
            }
            let device = host
                .device_by_id(&id)
                .ok_or_else(|| AudioIoError::DeviceNotFound {
                    direction,
                    device_id: raw.clone(),
                })?;
            let supported = match direction {
                StreamDirection::Input => device.supports_input(),
                StreamDirection::Output => device.supports_output(),
            };
            if !supported {
                return Err(AudioIoError::UnsupportedDirection {
                    device: raw.clone(),
                    direction,
                });
            }
            Ok(device)
        }
    }
}

pub(crate) fn select_stream_config(
    device: &Device,
    direction: StreamDirection,
    sample_rate: u32,
    frames_per_block: u32,
) -> Result<SelectedStreamConfig, AudioIoError> {
    let label = device_id_or_fallback(device);
    let ranges: Vec<cpal::SupportedStreamConfigRange> = match direction {
        StreamDirection::Input => device
            .supported_input_configs()
            .map_err(|source| AudioIoError::DeviceQuery {
                device: label.clone(),
                source,
            })?
            .collect(),
        StreamDirection::Output => device
            .supported_output_configs()
            .map_err(|source| AudioIoError::DeviceQuery {
                device: label.clone(),
                source,
            })?
            .collect(),
    };

    let mut rate_supported = false;
    let mut buffer_min = u32::MAX;
    let mut buffer_max = 0_u32;
    let mut best: Option<(u8, u16, SampleFormat)> = None;

    for range in ranges {
        if range.min_sample_rate() > sample_rate || sample_rate > range.max_sample_rate() {
            continue;
        }
        rate_supported = true;
        let (min, max) = match *range.buffer_size() {
            SupportedBufferSize::Range { min, max } => (min, max),
            SupportedBufferSize::Unknown => (1, u32::MAX),
        };
        if frames_per_block < min || frames_per_block > max {
            buffer_min = buffer_min.min(min);
            buffer_max = buffer_max.max(max);
            continue;
        }
        let rank = format_rank(range.sample_format());
        let candidate = (rank, range.channels(), range.sample_format());
        if best.is_none_or(|current| candidate < current) {
            best = Some(candidate);
        }
    }

    if !rate_supported {
        return Err(AudioIoError::UnsupportedSampleRate {
            device: label,
            direction,
            requested: sample_rate,
        });
    }
    let Some((_, channels, sample_format)) = best else {
        return Err(AudioIoError::UnsupportedBufferSize {
            device: label,
            direction,
            requested: frames_per_block,
            min: if buffer_min == u32::MAX {
                0
            } else {
                buffer_min
            },
            max: buffer_max,
        });
    };
    if format_rank(sample_format) == u8::MAX {
        return Err(AudioIoError::UnsupportedSampleFormat {
            device: label,
            sample_format: sample_format.to_string(),
        });
    }

    Ok(SelectedStreamConfig {
        config: StreamConfig {
            channels,
            sample_rate,
            buffer_size: BufferSize::Fixed(frames_per_block),
        },
        channels,
        sample_format,
    })
}

fn format_rank(format: SampleFormat) -> u8 {
    match format {
        SampleFormat::F32 => 0,
        SampleFormat::I16 => 1,
        SampleFormat::I32 => 2,
        SampleFormat::I24 => 3,
        SampleFormat::F64 => 4,
        SampleFormat::U16 => 5,
        SampleFormat::U32 => 6,
        SampleFormat::U24 => 7,
        SampleFormat::I8 => 8,
        SampleFormat::I64 => 9,
        SampleFormat::U8 => 10,
        SampleFormat::U64 => 11,
        _ => u8::MAX,
    }
}

fn build_input_stream(
    device: &Device,
    selected: &SelectedStreamConfig,
    queue: Arc<ArrayQueue<f32>>,
    frames_per_block: u32,
    gain: f32,
    counters: Arc<StreamCounters>,
) -> Result<Stream, AudioIoError> {
    let label = device_id_or_fallback(device);
    let build_error = |source| AudioIoError::StreamBuild {
        device: label.clone(),
        direction: StreamDirection::Input,
        source,
    };
    let stream = match selected.sample_format {
        SampleFormat::F32 => build_input::<f32>(
            device,
            &selected.config,
            queue,
            frames_per_block,
            gain,
            counters,
        ),
        SampleFormat::F64 => build_input::<f64>(
            device,
            &selected.config,
            queue,
            frames_per_block,
            gain,
            counters,
        ),
        SampleFormat::I8 => build_input::<i8>(
            device,
            &selected.config,
            queue,
            frames_per_block,
            gain,
            counters,
        ),
        SampleFormat::I16 => build_input::<i16>(
            device,
            &selected.config,
            queue,
            frames_per_block,
            gain,
            counters,
        ),
        SampleFormat::I24 => build_input::<cpal::I24>(
            device,
            &selected.config,
            queue,
            frames_per_block,
            gain,
            counters,
        ),
        SampleFormat::I32 => build_input::<i32>(
            device,
            &selected.config,
            queue,
            frames_per_block,
            gain,
            counters,
        ),
        SampleFormat::I64 => build_input::<i64>(
            device,
            &selected.config,
            queue,
            frames_per_block,
            gain,
            counters,
        ),
        SampleFormat::U8 => build_input::<u8>(
            device,
            &selected.config,
            queue,
            frames_per_block,
            gain,
            counters,
        ),
        SampleFormat::U16 => build_input::<u16>(
            device,
            &selected.config,
            queue,
            frames_per_block,
            gain,
            counters,
        ),
        SampleFormat::U24 => build_input::<cpal::U24>(
            device,
            &selected.config,
            queue,
            frames_per_block,
            gain,
            counters,
        ),
        SampleFormat::U32 => build_input::<u32>(
            device,
            &selected.config,
            queue,
            frames_per_block,
            gain,
            counters,
        ),
        SampleFormat::U64 => build_input::<u64>(
            device,
            &selected.config,
            queue,
            frames_per_block,
            gain,
            counters,
        ),
        other => {
            return Err(AudioIoError::UnsupportedSampleFormat {
                device: label,
                sample_format: other.to_string(),
            });
        }
    };
    stream.map_err(build_error)
}

fn build_input<T>(
    device: &Device,
    config: &StreamConfig,
    queue: Arc<ArrayQueue<f32>>,
    frames_per_block: u32,
    gain: f32,
    counters: Arc<StreamCounters>,
) -> Result<Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels);
    let mut processor = CaptureProcessor::new(frames_per_block, gain);
    let data_counters = Arc::clone(&counters);
    let error_counters = counters;
    device.build_input_stream::<T, _, _>(
        *config,
        move |data: &[T], _info| {
            let started = Instant::now();
            let mut outcome = InputCallbackOutcome::default();
            processor.process(data, channels, &queue, &mut outcome);
            let elapsed = started.elapsed();
            data_counters.record_input(&outcome, elapsed);
        },
        move |_error| error_counters.record_stream_error(),
        None,
    )
}

pub(crate) fn build_output_stream(
    device: &Device,
    selected: &SelectedStreamConfig,
    queue: Arc<ArrayQueue<f32>>,
    counters: Arc<StreamCounters>,
) -> Result<Stream, AudioIoError> {
    let label = device_id_or_fallback(device);
    let build_error = |source| AudioIoError::StreamBuild {
        device: label.clone(),
        direction: StreamDirection::Output,
        source,
    };
    let stream = match selected.sample_format {
        SampleFormat::F32 => build_output::<f32>(device, &selected.config, queue, counters),
        SampleFormat::F64 => build_output::<f64>(device, &selected.config, queue, counters),
        SampleFormat::I8 => build_output::<i8>(device, &selected.config, queue, counters),
        SampleFormat::I16 => build_output::<i16>(device, &selected.config, queue, counters),
        SampleFormat::I24 => build_output::<cpal::I24>(device, &selected.config, queue, counters),
        SampleFormat::I32 => build_output::<i32>(device, &selected.config, queue, counters),
        SampleFormat::I64 => build_output::<i64>(device, &selected.config, queue, counters),
        SampleFormat::U8 => build_output::<u8>(device, &selected.config, queue, counters),
        SampleFormat::U16 => build_output::<u16>(device, &selected.config, queue, counters),
        SampleFormat::U24 => build_output::<cpal::U24>(device, &selected.config, queue, counters),
        SampleFormat::U32 => build_output::<u32>(device, &selected.config, queue, counters),
        SampleFormat::U64 => build_output::<u64>(device, &selected.config, queue, counters),
        other => {
            return Err(AudioIoError::UnsupportedSampleFormat {
                device: label,
                sample_format: other.to_string(),
            });
        }
    };
    stream.map_err(build_error)
}

fn build_output<T>(
    device: &Device,
    config: &StreamConfig,
    queue: Arc<ArrayQueue<f32>>,
    counters: Arc<StreamCounters>,
) -> Result<Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels);
    let data_counters = Arc::clone(&counters);
    let error_counters = counters;
    device.build_output_stream::<T, _, _>(
        *config,
        move |data: &mut [T], _info| {
            let started = Instant::now();
            let mut outcome = OutputCallbackOutcome::default();
            process_output_block(data, channels, &queue, &mut outcome);
            let elapsed = started.elapsed();
            data_counters.record_output(&outcome, elapsed);
        },
        move |_error| error_counters.record_stream_error(),
        None,
    )
}

pub(crate) fn device_id_or_fallback(device: &Device) -> String {
    device
        .id()
        .map(|id| id.to_string())
        .unwrap_or_else(|_| "<unknown>".to_owned())
}

pub(crate) fn device_name(device: &Device) -> String {
    device
        .description()
        .map(|description| description.name().to_owned())
        .unwrap_or_else(|_| device_id_or_fallback(device))
}

pub(crate) fn device_label(device: &Device, selection: &DeviceSelection) -> String {
    match selection {
        DeviceSelection::Default => device_id_or_fallback(device),
        DeviceSelection::Id(id) => id.clone(),
    }
}

pub(crate) fn selection_label(selection: &DeviceSelection) -> String {
    match selection {
        DeviceSelection::Default => "<default>".to_owned(),
        DeviceSelection::Id(id) => id.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        assert!(MonitorConfig::default().validate().is_ok());
    }

    #[test]
    fn rejects_frames_per_block_outside_engine_range() {
        let config = MonitorConfig {
            frames_per_block: MIN_FRAMES_PER_BLOCK - 1,
            ..MonitorConfig::default()
        };
        assert!(matches!(
            config.validate(),
            Err(AudioIoError::InvalidFramesPerBlock { .. })
        ));

        let config = MonitorConfig {
            frames_per_block: MAX_FRAMES_PER_BLOCK + 1,
            ..MonitorConfig::default()
        };
        assert!(matches!(
            config.validate(),
            Err(AudioIoError::InvalidFramesPerBlock { .. })
        ));
    }

    #[test]
    fn rejects_invalid_gain() {
        for gain in [-1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let config = MonitorConfig {
                gain,
                ..MonitorConfig::default()
            };
            assert!(matches!(
                config.validate(),
                Err(AudioIoError::InvalidGain { .. })
            ));
        }
    }

    #[test]
    fn rejects_inconsistent_ring_prefill() {
        for (ring_blocks, prefill_blocks) in [(1, 1), (4, 0), (4, 4), (4, 5)] {
            let config = MonitorConfig {
                ring_blocks,
                prefill_blocks,
                ..MonitorConfig::default()
            };
            assert!(matches!(
                config.validate(),
                Err(AudioIoError::InvalidRingConfig { .. })
            ));
        }
    }

    #[test]
    fn reports_malformed_device_identifier() {
        let config = MonitorConfig {
            host: None,
            input: DeviceSelection::Id("missing-host-separator".to_owned()),
            ..MonitorConfig::default()
        };
        assert!(matches!(
            resolve_host(&config),
            Err(AudioIoError::InvalidDeviceId { .. })
        ));
    }
}
