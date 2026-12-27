//! Typed protocol errors.

use thiserror::Error;

/// Errors returned while parsing, authenticating or sealing protocol packets.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    /// A token string is not 64 hexadecimal characters.
    #[error("session token must be 64 hexadecimal characters")]
    InvalidToken,
    /// The operating system random source failed.
    #[error("operating system random source failed")]
    RandomUnavailable,
    /// A packet is malformed.
    #[error("invalid packet: {0}")]
    InvalidPacket(&'static str),
    /// Packet authentication failed.
    #[error("packet authentication failed")]
    AuthenticationFailed,
    /// An authentic packet was replayed or is outside the replay window.
    #[error("packet sequence was replayed or is too old")]
    ReplayedPacket {
        /// Sequence number of the rejected packet.
        sequence: u64,
    },
    /// Key material could not be derived.
    #[error("key derivation failed")]
    KeyDerivation,
}
