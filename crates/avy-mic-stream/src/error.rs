//! Typed errors for UDP streaming sessions.

use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use avy_mic_protocol::ProtocolError;
use thiserror::Error;

/// Errors returned while binding, handshaking or exchanging stream packets.
#[derive(Debug, Error)]
pub enum StreamError {
    /// The UDP socket could not be bound.
    #[error("failed to bind UDP socket at {addr}: {source}")]
    Bind {
        /// Requested local address.
        addr: SocketAddr,
        /// Operating system error.
        #[source]
        source: io::Error,
    },
    /// A datagram could not be sent.
    #[error("failed to send UDP datagram to {peer}: {source}")]
    Send {
        /// Destination address.
        peer: SocketAddr,
        /// Operating system error.
        #[source]
        source: io::Error,
    },
    /// A datagram could not be received.
    #[error("failed to receive UDP datagram: {source}")]
    Receive {
        /// Operating system error.
        #[source]
        source: io::Error,
    },
    /// A local socket option or address query failed.
    #[error("UDP socket operation failed: {source}")]
    Socket {
        /// Operating system error.
        #[source]
        source: io::Error,
    },
    /// The server did not complete the handshake before the deadline.
    #[error("handshake with {peer} timed out after {timeout:?}")]
    HandshakeTimeout {
        /// Server address.
        peer: SocketAddr,
        /// Total handshake timeout.
        timeout: Duration,
    },
    /// The server response was present but failed protocol validation.
    #[error("handshake with {peer} failed: {source}")]
    Handshake {
        /// Server address.
        peer: SocketAddr,
        /// Protocol error from the accept packet.
        #[source]
        source: ProtocolError,
    },
    /// Local protocol processing failed.
    #[error("protocol failure: {source}")]
    Protocol {
        /// Underlying protocol error.
        #[source]
        source: ProtocolError,
    },
    /// A caller supplied an unusable session parameter.
    #[error("invalid stream configuration: {reason}")]
    InvalidConfig {
        /// Description of the rejected parameter.
        reason: &'static str,
    },
}
