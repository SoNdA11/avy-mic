//! Shared audio contracts for the avy-mic engine.
//!
//! These types describe audio formats crossing crate boundaries. They are
//! backend-agnostic and deliberately free of device or transport concerns.

#![warn(missing_docs)]

mod resample;

pub use resample::{Resampler, resample};

use std::fmt;

use serde::{Deserialize, Serialize};

/// Lowest supported sample rate in hertz.
pub const MIN_SAMPLE_RATE: u32 = 8_000;
/// Highest supported sample rate in hertz.
pub const MAX_SAMPLE_RATE: u32 = 384_000;
/// Highest supported number of channels.
pub const MAX_CHANNELS: u16 = 32;
/// Lowest supported number of frames per processing block.
pub const MIN_FRAMES_PER_BLOCK: u32 = 16;
/// Highest supported number of frames per processing block.
pub const MAX_FRAMES_PER_BLOCK: u32 = 8_192;

/// Audio sample rate in hertz, validated to [`MIN_SAMPLE_RATE`]`..=`[`MAX_SAMPLE_RATE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct SampleRate(u32);

impl SampleRate {
    /// 48 kHz, the default engine sample rate.
    pub const HZ_48K: Self = Self(48_000);

    /// Validates `hertz` against the supported range.
    ///
    /// # Errors
    /// Returns [`AudioFormatError::SampleRateOutOfRange`] when `hertz` is outside
    /// the supported range.
    pub const fn new(hertz: u32) -> Result<Self, AudioFormatError> {
        if hertz < MIN_SAMPLE_RATE || hertz > MAX_SAMPLE_RATE {
            Err(AudioFormatError::SampleRateOutOfRange {
                value: hertz,
                min: MIN_SAMPLE_RATE,
                max: MAX_SAMPLE_RATE,
            })
        } else {
            Ok(Self(hertz))
        }
    }

    /// Returns the rate in hertz.
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl TryFrom<u32> for SampleRate {
    type Error = AudioFormatError;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<SampleRate> for u32 {
    fn from(value: SampleRate) -> Self {
        value.0
    }
}

impl fmt::Display for SampleRate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} Hz", self.0)
    }
}

/// Number of interleaved channels, validated to `1..=`[`MAX_CHANNELS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct ChannelCount(u16);

impl ChannelCount {
    /// Single-channel audio.
    pub const MONO: Self = Self(1);
    /// Two-channel audio.
    pub const STEREO: Self = Self(2);

    /// Validates `count` against the supported range.
    ///
    /// # Errors
    /// Returns [`AudioFormatError::ChannelCountOutOfRange`] when `count` is zero
    /// or above [`MAX_CHANNELS`].
    pub const fn new(count: u16) -> Result<Self, AudioFormatError> {
        if count == 0 || count > MAX_CHANNELS {
            Err(AudioFormatError::ChannelCountOutOfRange {
                value: count,
                max: MAX_CHANNELS,
            })
        } else {
            Ok(Self(count))
        }
    }

    /// Returns the channel count.
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl TryFrom<u16> for ChannelCount {
    type Error = AudioFormatError;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<ChannelCount> for u16 {
    fn from(value: ChannelCount) -> Self {
        value.0
    }
}

/// Encoding of interleaved PCM samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SampleFormat {
    /// 32-bit IEEE floating point.
    #[serde(rename = "f32")]
    F32,
    /// 16-bit signed integer.
    #[serde(rename = "i16")]
    I16,
}

impl SampleFormat {
    /// Size of one sample in bytes.
    pub const fn bytes_per_sample(self) -> usize {
        match self {
            Self::F32 => 4,
            Self::I16 => 2,
        }
    }
}

/// Complete PCM format of an audio stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioFormat {
    /// Samples per second.
    pub sample_rate: SampleRate,
    /// Number of interleaved channels.
    pub channels: ChannelCount,
    /// Encoding of each sample.
    pub sample_format: SampleFormat,
}

impl AudioFormat {
    /// Creates a format from already validated components.
    pub const fn new(
        sample_rate: SampleRate,
        channels: ChannelCount,
        sample_format: SampleFormat,
    ) -> Self {
        Self {
            sample_rate,
            channels,
            sample_format,
        }
    }

    /// Size of one frame (one sample per channel) in bytes.
    pub const fn bytes_per_frame(self) -> usize {
        self.channels.get() as usize * self.sample_format.bytes_per_sample()
    }

    /// Uncompressed byte rate in bytes per second.
    pub const fn bytes_per_second(self) -> u64 {
        self.sample_rate.get() as u64 * self.bytes_per_frame() as u64
    }
}

/// Error returned when an audio format value violates its invariants.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AudioFormatError {
    /// Sample rate is outside the supported range.
    #[error("sample rate {value} Hz is outside the supported range {min}..={max} Hz")]
    SampleRateOutOfRange {
        /// Rejected value in hertz.
        value: u32,
        /// Lowest supported rate in hertz.
        min: u32,
        /// Highest supported rate in hertz.
        max: u32,
    },
    /// Channel count is outside the supported range.
    #[error("channel count {value} is outside the supported range 1..={max}")]
    ChannelCountOutOfRange {
        /// Rejected channel count.
        value: u16,
        /// Highest supported channel count.
        max: u16,
    },
}
