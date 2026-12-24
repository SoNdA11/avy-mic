//! Authenticated framing protocol for avy-mic PCM audio streams.
//!
//! Protocol v1 carries fixed 10 ms mono 48 kHz PCM16 blocks over UDP. A
//! 256-bit pre-shared session token authenticates a two-message handshake
//! (HMAC-SHA256) and derives a directional AES-256-GCM key (HKDF-SHA256).
//! Audio datagrams carry an authenticated header, a sequence number and a
//! replay window.
//!
//! This crate performs no network I/O and contains no unsafe code. The full
//! wire specification is documented in `docs/protocol-v1.md`.

#![warn(missing_docs)]

mod audio;
mod control;
mod crypto;
mod error;
mod handshake;
mod pcm;
mod token;

pub use audio::{MediaReceiver, MediaSender, ReceivedBlock};
pub use control::ControlMessage;
pub use error::ProtocolError;
pub use handshake::{ClientHandshake, ServerAcceptance, ServerHandshake};
pub use pcm::{decode_pcm16, encode_pcm16};
pub use token::SessionToken;

/// Protocol version encoded in every packet.
pub const PROTOCOL_VERSION: u8 = 1;
/// Magic bytes at the start of every packet.
pub const MAGIC: [u8; 4] = *b"AVYM";
/// Packet type for a client hello.
pub const PACKET_HELLO: u8 = 1;
/// Packet type for a server accept response.
pub const PACKET_ACCEPT: u8 = 2;
/// Packet type for an encrypted audio block.
pub const PACKET_AUDIO: u8 = 3;
/// Packet type for a control message (soundboard trigger).
pub const PACKET_CONTROL: u8 = 4;

/// Control action: play a pad.
pub const CONTROL_PLAY: u8 = 1;
/// Control action: stop a pad.
pub const CONTROL_STOP: u8 = 2;
/// Control action: stop all pads.
pub const CONTROL_STOP_ALL: u8 = 3;

/// Codec identifier for mono 16-bit little-endian PCM.
pub const CODEC_PCM16: u8 = 0;

/// Session token length in bytes.
pub const TOKEN_LEN: usize = 32;
/// Client nonce length in bytes.
pub const CLIENT_NONCE_LEN: usize = 16;
/// Server nonce length in bytes.
pub const SERVER_NONCE_LEN: usize = 16;
/// HMAC-SHA256 tag length in bytes.
pub const MAC_LEN: usize = 32;
/// AES-GCM authentication tag length in bytes.
pub const AEAD_TAG_LEN: usize = 16;

/// Protocol v1 engine sample rate in hertz.
pub const SAMPLE_RATE_HZ: u32 = 48_000;
/// Frames in one fixed protocol audio block (10 ms at 48 kHz).
pub const FRAMES_PER_BLOCK: usize = 480;
/// Bytes in one mono PCM16 block.
pub const PCM_BLOCK_BYTES: usize = FRAMES_PER_BLOCK * 2;

/// Length of a hello packet (magic, version, type, nonce, HMAC tag).
pub const HELLO_PACKET_LEN: usize = 4 + 1 + 1 + CLIENT_NONCE_LEN + MAC_LEN;
/// Length of an accept packet (magic, version, type, both nonces, HMAC tag).
pub const ACCEPT_PACKET_LEN: usize = 4 + 1 + 1 + CLIENT_NONCE_LEN + SERVER_NONCE_LEN + MAC_LEN;
/// Length of an audio packet header.
pub const AUDIO_HEADER_LEN: usize = 4 + 1 + 1 + 1 + 1 + 8 + 2;
/// Length of an encrypted PCM16 audio packet.
pub const AUDIO_PACKET_LEN: usize = AUDIO_HEADER_LEN + PCM_BLOCK_BYTES + AEAD_TAG_LEN;

/// Largest valid protocol v1 packet.
pub const MAX_PACKET_LEN: usize = AUDIO_PACKET_LEN;

/// Validates the common packet header and returns the packet type byte.
///
/// # Errors
/// Returns [`ProtocolError::InvalidPacket`] when the packet is too short, has
/// invalid magic bytes or uses a different protocol version.
pub fn packet_type(packet: &[u8]) -> Result<u8, ProtocolError> {
    if packet.len() < 6 {
        return Err(ProtocolError::InvalidPacket(
            "packet shorter than common header",
        ));
    }
    if !packet.starts_with(&MAGIC) {
        return Err(ProtocolError::InvalidPacket("bad magic"));
    }
    if packet[4] != PROTOCOL_VERSION {
        return Err(ProtocolError::InvalidPacket("unsupported version"));
    }
    Ok(packet[5])
}
