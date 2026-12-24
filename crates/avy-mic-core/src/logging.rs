//! Process-wide logging initialization.

use tracing::Level;

use crate::config::{LogLevel, LoggingConfig};

/// Errors returned when initializing logging.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LoggingError {
    /// A global tracing subscriber is already installed in this process.
    #[error("global logging subscriber is already initialized")]
    AlreadyInitialized,
}

/// Installs the global tracing subscriber at the configured level.
///
/// # Errors
/// Returns [`LoggingError::AlreadyInitialized`] if a global subscriber was
/// already installed in this process.
pub fn init_logging(config: &LoggingConfig) -> Result<(), LoggingError> {
    tracing_subscriber::fmt()
        .with_max_level(to_tracing_level(config.level))
        .with_writer(std::io::stderr)
        .try_init()
        .map_err(|_| LoggingError::AlreadyInitialized)
}

const fn to_tracing_level(level: LogLevel) -> Level {
    match level {
        LogLevel::Error => Level::ERROR,
        LogLevel::Warn => Level::WARN,
        LogLevel::Info => Level::INFO,
        LogLevel::Debug => Level::DEBUG,
        LogLevel::Trace => Level::TRACE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_levels_map_to_tracing_levels() {
        assert_eq!(to_tracing_level(LogLevel::Error), Level::ERROR);
        assert_eq!(to_tracing_level(LogLevel::Warn), Level::WARN);
        assert_eq!(to_tracing_level(LogLevel::Info), Level::INFO);
        assert_eq!(to_tracing_level(LogLevel::Debug), Level::DEBUG);
        assert_eq!(to_tracing_level(LogLevel::Trace), Level::TRACE);
    }
}
