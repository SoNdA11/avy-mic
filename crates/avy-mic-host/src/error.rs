//! Typed errors at the host session boundary.

use avy_mic_audio_io::AudioIoError;
use avy_mic_codec::CodecError;
use avy_mic_mixer::MixerError;
use avy_mic_soundboard::SoundboardError;
use avy_mic_stream::StreamError;
use thiserror::Error;

use crate::virtual_mic::VirtualMicError;

/// Errors returned while configuring, starting or stepping a receive session.
#[derive(Debug, Error)]
pub enum HostError {
    /// The virtual microphone modules could not be created.
    #[error(transparent)]
    VirtualMic(#[from] VirtualMicError),
    /// A playback session could not be opened or started.
    #[error(transparent)]
    Playback(#[from] AudioIoError),
    /// The UDP receiver failed.
    #[error(transparent)]
    Stream(#[from] StreamError),
    /// The soundboard rejected a sound or pad operation.
    #[error(transparent)]
    Soundboard(#[from] SoundboardError),
    /// The mixer rejected a channel operation.
    #[error(transparent)]
    Mixer(#[from] MixerError),
    /// The audio decoder could not be initialized.
    #[error(transparent)]
    Codec(#[from] CodecError),
    /// Configuration parameters are inconsistent or out of range.
    #[error("invalid receive configuration: {0}")]
    InvalidConfig(String),
    /// The shared soundboard state lock was poisoned.
    #[error("soundboard state is unavailable")]
    SoundboardPoisoned,
}
