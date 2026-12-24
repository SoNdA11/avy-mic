use thiserror::Error;

/// Errors returned by the voice crate.
#[derive(Debug, Error)]
pub enum VoiceError {
    /// An invalid parameter was supplied.
    #[error("invalid voice parameter: {0}")]
    InvalidParameter(String),
    /// The supplied buffer length is invalid.
    #[error("invalid buffer length: {0}")]
    InvalidBuffer(usize),
}
