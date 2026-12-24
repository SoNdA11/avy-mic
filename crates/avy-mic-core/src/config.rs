//! Configuration model, TOML parsing and semantic validation.
//!
//! Unknown fields are rejected so typos in user-edited files fail loudly
//! instead of silently falling back to defaults.

use avy_mic_audio::SampleRate;
use serde::{Deserialize, Serialize};

use crate::error::ConfigError;

/// Lowest supported number of frames per processing block.
pub const MIN_FRAMES_PER_BLOCK: u32 = 16;
/// Highest supported number of frames per processing block.
pub const MAX_FRAMES_PER_BLOCK: u32 = 8_192;

/// Maximum log level emitted by the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    /// Only errors.
    Error,
    /// Errors and warnings.
    Warn,
    /// Errors, warnings and informational events.
    #[default]
    Info,
    /// Up to debug diagnostics.
    Debug,
    /// All events, including trace diagnostics.
    Trace,
}

/// Logging settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct LoggingConfig {
    /// Maximum log level that is emitted.
    pub level: LogLevel,
}

/// Engine audio settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AudioConfig {
    /// Sample rate used by the local audio engine.
    pub sample_rate: SampleRate,
    /// Frames processed per audio callback block.
    pub frames_per_block: u32,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            sample_rate: SampleRate::HZ_48K,
            // 480 frames at 48 kHz equals a 10 ms processing block.
            frames_per_block: 480,
        }
    }
}

/// Root configuration document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct AppConfig {
    /// Logging settings.
    pub logging: LoggingConfig,
    /// Audio engine settings.
    pub audio: AudioConfig,
}

impl AppConfig {
    /// Parses and validates configuration from a TOML string.
    ///
    /// # Errors
    /// Returns [`ConfigError::Parse`] for invalid TOML or schema violations and
    /// [`ConfigError::FramesPerBlockOutOfRange`] for out-of-range values.
    pub fn from_toml_str(input: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(input)?;
        config.validate()?;
        Ok(config)
    }

    /// Validates and serializes the configuration as TOML.
    ///
    /// # Errors
    /// Returns [`ConfigError::FramesPerBlockOutOfRange`] when validation fails
    /// and [`ConfigError::Serialize`] when serialization fails.
    pub fn to_toml_string(&self) -> Result<String, ConfigError> {
        self.validate()?;
        Ok(toml::to_string(self)?)
    }

    /// Checks invariants that the type system does not enforce.
    ///
    /// # Errors
    /// Returns [`ConfigError::FramesPerBlockOutOfRange`] when
    /// `audio.frames_per_block` is outside the supported range.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let value = self.audio.frames_per_block;
        if !(MIN_FRAMES_PER_BLOCK..=MAX_FRAMES_PER_BLOCK).contains(&value) {
            return Err(ConfigError::FramesPerBlockOutOfRange {
                value,
                min: MIN_FRAMES_PER_BLOCK,
                max: MAX_FRAMES_PER_BLOCK,
            });
        }
        Ok(())
    }
}
