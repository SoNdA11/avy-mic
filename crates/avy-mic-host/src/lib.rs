//! Host-side receive session orchestration.
//!
//! This crate wires the authenticated UDP receiver, jitter buffer, decoder,
//! voice chain, mixer, soundboard and playback sessions (local monitoring and the Linux PipeWire
//! virtual microphone) into one reusable [`ReceiveSession`]. The CLI and the
//! desktop application both drive the same implementation.

#![warn(missing_docs)]

mod error;
mod pairing;
mod playout;
mod routing;
mod session;
mod soundboard;
mod virtual_mic;

pub use error::HostError;
pub use pairing::Pairing;
pub use routing::Routing;
pub use session::{
    LiveHandle, LiveSettings, MAX_DEPTH_BLOCKS, ReceiveConfig, ReceiveInfo, ReceiveSession,
    SessionSnapshot,
};
pub use soundboard::{BEEP_PAD_ID, PadConfig, SoundboardHandle};
pub use virtual_mic::{SINK_NAME, SOURCE_NAME, VirtualMic, VirtualMicError};
