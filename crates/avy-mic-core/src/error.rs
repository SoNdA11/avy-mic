//! Typed errors for configuration handling.

/// Errors produced while loading, validating or saving configuration.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The input is not valid TOML or does not match the configuration schema.
    #[error("failed to parse configuration: {0}")]
    Parse(#[from] toml::de::Error),
    /// Frames per processing block is outside the supported range.
    #[error("audio.frames_per_block must be between {min} and {max}, got {value}")]
    FramesPerBlockOutOfRange {
        /// Rejected value.
        value: u32,
        /// Lowest supported value.
        min: u32,
        /// Highest supported value.
        max: u32,
    },
    /// The configuration could not be serialized to TOML.
    #[error("failed to serialize configuration: {0}")]
    Serialize(#[from] toml::ser::Error),
}
