//! Authenticated UDP streaming sessions for avy-mic.
//!
//! [`StreamReceiver`] is the server side of protocol v2: token handshake,
//! session binding to one peer, decryption, replay rejection, control message
//! delivery and the encrypted return channel. [`StreamSender`] is the matching
//! client used by development tools and tests. [`JitterBuffer`] schedules the
//! received packets for playout. Network threads never perform audio device
//! callbacks; callers move blocks into their own bounded queue.

#![warn(missing_docs)]

mod error;
mod handshake_guard;
mod jitter;
mod receiver;
mod sender;

pub use error::StreamError;
pub use handshake_guard::HandshakeLimits;
pub use jitter::{JitterBuffer, JitterStats, Playout};
pub use receiver::{AudioPacket, ReceiverStats, StreamReceiver};
pub use sender::StreamSender;

use std::io;

/// Errors that mean "no datagram right now" on a UDP socket, including ICMP
/// rejections caused by earlier sends.
fn is_transient(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock
            | io::ErrorKind::TimedOut
            | io::ErrorKind::Interrupted
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionRefused
    )
}
