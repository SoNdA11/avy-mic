//! Foundation contracts for the avy-mic engine: configuration, typed errors and
//! logging setup. This crate stays independent of audio backends, transport
//! and user interfaces.

#![warn(missing_docs)]

pub mod config;
pub mod error;
pub mod logging;

pub use config::{
    AppConfig, AudioConfig, LogLevel, LoggingConfig, MAX_FRAMES_PER_BLOCK, MIN_FRAMES_PER_BLOCK,
};
pub use error::ConfigError;
pub use logging::{LoggingError, init_logging};
