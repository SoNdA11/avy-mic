//! Typed errors for audio device enumeration and local monitor sessions.

use thiserror::Error;

use crate::device::StreamDirection;

/// Errors returned by audio device enumeration and local monitor sessions.
#[derive(Debug, Error)]
pub enum AudioIoError {
    /// The requested host API is unknown or not reachable.
    #[error("audio host `{host}` is not available: {source}")]
    HostUnavailable {
        /// Requested host name.
        host: String,
        /// Backend error describing why the host is unavailable.
        #[source]
        source: cpal::Error,
    },
    /// A device identifier does not belong to the host requested in the configuration.
    #[error("device host `{device_host}` does not match requested host `{requested_host}`")]
    HostMismatch {
        /// Host requested in the configuration.
        requested_host: String,
        /// Host encoded in the device identifier.
        device_host: String,
    },
    /// Explicit input and output devices belong to different hosts.
    #[error("input device `{input}` and output device `{output}` belong to different hosts")]
    DeviceHostMismatch {
        /// Input device identifier.
        input: String,
        /// Output device identifier.
        output: String,
    },
    /// A device identifier could not be parsed.
    #[error("invalid device identifier `{device_id}`: {source}")]
    InvalidDeviceId {
        /// Rejected identifier.
        device_id: String,
        /// Backend parsing error.
        #[source]
        source: cpal::Error,
    },
    /// The host has no default device for the requested direction.
    #[error("host `{host}` has no default {direction} device")]
    DefaultDeviceMissing {
        /// Host name.
        host: String,
        /// Direction without a default device.
        direction: StreamDirection,
    },
    /// An explicitly selected device is not present on the host.
    #[error("{direction} device `{device_id}` was not found on the selected host")]
    DeviceNotFound {
        /// Direction the device was selected for.
        direction: StreamDirection,
        /// Device identifier.
        device_id: String,
    },
    /// The device configuration could not be queried.
    #[error("failed to query device `{device}`: {source}")]
    DeviceQuery {
        /// Device identifier.
        device: String,
        /// Backend error.
        #[source]
        source: cpal::Error,
    },
    /// The device reported an unusable configuration.
    #[error("device `{device}` has an invalid configuration: {reason}")]
    InvalidDeviceConfig {
        /// Device identifier.
        device: String,
        /// Description of the violated invariant.
        reason: &'static str,
    },
    /// The device cannot operate at the engine sample rate.
    #[error("device `{device}` does not support {requested} Hz for {direction}")]
    UnsupportedSampleRate {
        /// Device identifier.
        device: String,
        /// Stream direction.
        direction: StreamDirection,
        /// Requested sample rate in hertz.
        requested: u32,
    },
    /// The requested block size is outside the range supported by the device.
    #[error(
        "device `{device}` does not support {requested}-frame {direction} blocks (supported: {min}..={max})"
    )]
    UnsupportedBufferSize {
        /// Device identifier.
        device: String,
        /// Stream direction.
        direction: StreamDirection,
        /// Requested frames per block.
        requested: u32,
        /// Minimum supported frames per block.
        min: u32,
        /// Maximum supported frames per block.
        max: u32,
    },
    /// The device uses a sample format this build cannot convert.
    #[error("device `{device}` uses unsupported sample format `{sample_format}`")]
    UnsupportedSampleFormat {
        /// Device identifier.
        device: String,
        /// Backend format label.
        sample_format: String,
    },
    /// The device does not support the requested stream direction.
    #[error("device `{device}` does not support {direction} streams")]
    UnsupportedDirection {
        /// Device identifier.
        device: String,
        /// Requested stream direction.
        direction: StreamDirection,
    },
    /// The stream could not be created.
    #[error("failed to build {direction} stream for device `{device}`: {source}")]
    StreamBuild {
        /// Device identifier.
        device: String,
        /// Stream direction.
        direction: StreamDirection,
        /// Backend error.
        #[source]
        source: cpal::Error,
    },
    /// The stream could not be started.
    #[error("failed to start {direction} stream for device `{device}`: {source}")]
    StreamPlay {
        /// Device identifier.
        device: String,
        /// Stream direction.
        direction: StreamDirection,
        /// Backend error.
        #[source]
        source: cpal::Error,
    },
    /// Frames per block is outside the supported engine range.
    #[error("frames_per_block must be between {min} and {max}, got {value}")]
    InvalidFramesPerBlock {
        /// Rejected value.
        value: u32,
        /// Lowest supported value.
        min: u32,
        /// Highest supported value.
        max: u32,
    },
    /// Gain is not a finite, non-negative linear factor.
    #[error("gain must be finite and non-negative, got {value}")]
    InvalidGain {
        /// Rejected value.
        value: f32,
    },
    /// Ring buffer capacity or prefill is inconsistent.
    #[error(
        "invalid ring configuration: ring_blocks must be at least 2 and prefill_blocks must be between 1 and ring_blocks - 1 (got ring_blocks={ring_blocks}, prefill_blocks={prefill_blocks})"
    )]
    InvalidRingConfig {
        /// Requested ring capacity in blocks.
        ring_blocks: u32,
        /// Requested prefill in blocks.
        prefill_blocks: u32,
    },
    /// Ring buffer capacity in frames overflows `usize`.
    #[error(
        "ring capacity {blocks} blocks of {frames_per_block} frames overflows addressable memory"
    )]
    RingCapacityOverflow {
        /// Requested ring capacity in blocks.
        blocks: u32,
        /// Frames per engine block.
        frames_per_block: u32,
    },
}
