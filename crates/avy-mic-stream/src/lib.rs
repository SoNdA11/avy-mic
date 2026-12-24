//! Authenticated UDP streaming sessions for avy-mic.
//!
//! [`StreamReceiver`] handles the server side of protocol v1: token handshake,
//! session binding to one peer address, AES-GCM decryption, replay rejection
//! and delivery of fixed `f32` audio blocks. [`StreamSender`] is the matching
//! client used by development tools and tests. Network threads never perform
//! audio device callbacks; callers move blocks into their own bounded queue.

#![warn(missing_docs)]

mod error;
mod jitter;
mod receiver;
mod sender;

pub use error::StreamError;
pub use jitter::JitterBuffer;
pub use receiver::{ReceiverStats, StreamReceiver};
pub use sender::StreamSender;
