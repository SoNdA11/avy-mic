//! Errors reported to the webview.

use avy_mic_audio_io::AudioIoError;
use avy_mic_host::HostError;
use avy_mic_protocol::ProtocolError;
use serde::{Serialize, Serializer};

#[derive(Debug, thiserror::Error)]
pub(crate) enum DesktopError {
    #[error("a session is already running")]
    AlreadyRunning,
    #[error("{0}")]
    Invalid(&'static str),
    #[error("unknown pad `{0}`")]
    UnknownPad(String),
    #[error("the session thread stopped unexpectedly")]
    SessionThread,
    #[error("the application state is unusable, please restart avy-mic")]
    Poisoned,
    #[error("cannot access application data: {0}")]
    Storage(#[from] std::io::Error),
    #[error("cannot save application data: {0}")]
    Serialize(#[from] serde_json::Error),
    #[error(transparent)]
    Host(#[from] HostError),
    #[error(transparent)]
    Audio(#[from] AudioIoError),
    #[error(transparent)]
    Token(#[from] ProtocolError),
}

/// Tauri rejects the frontend promise with the message.
impl Serialize for DesktopError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}
