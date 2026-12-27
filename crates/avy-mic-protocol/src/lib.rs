//! Authenticated framing protocol for avy-mic audio streams.
//!
//! Protocol v2 carries fixed 10 ms mono 48 kHz blocks (PCM16 or Opus) over
//! UDP. A 256-bit pre-shared session token authenticates a two-message
//! handshake that also performs an ephemeral P-256 key agreement, so recorded
//! traffic stays confidential even if the token leaks later. All packets after
//! the handshake, in both directions, are sealed with AES-256-GCM and covered
//! by per-type replay windows.
//!
//! This crate performs no network I/O and contains no unsafe code. The full
//! wire specification is documented in `docs/protocol-v2.md`.

#![warn(missing_docs)]

mod channel;
mod crypto;
mod error;
mod handshake;
mod message;
mod pcm;
mod token;

pub use channel::{Opened, SecureChannel};
pub use error::ProtocolError;
pub use handshake::{ClientHandshake, ServerAcceptance, ServerHandshake, SessionId};
pub use message::{ControlAction, ControlMessage, PadInfo, ServerMessage};
pub use pcm::{decode_pcm16, encode_pcm16};
pub use token::SessionToken;

/// Protocol version encoded in every packet.
pub const PROTOCOL_VERSION: u8 = 2;
/// Magic bytes at the start of every packet.
pub const MAGIC: [u8; 4] = *b"AVYM";
/// Packet type for a client hello.
pub const PACKET_HELLO: u8 = 1;
/// Packet type for a server accept response.
pub const PACKET_ACCEPT: u8 = 2;
/// Packet type for an encrypted audio block (client to server).
pub const PACKET_AUDIO: u8 = 3;
/// Packet type for an encrypted control message (client to server).
pub const PACKET_CONTROL: u8 = 4;
/// Packet type for an encrypted server message (server to client).
pub const PACKET_SERVER: u8 = 5;

/// Codec identifier for mono 16-bit little-endian PCM.
pub const CODEC_PCM16: u8 = 0;
/// Codec identifier for a mono 10 ms Opus packet.
pub const CODEC_OPUS: u8 = 1;

/// Maximum pad identifier length in bytes.
pub const MAX_PAD_ID_LEN: usize = 64;
/// Maximum pad label length in bytes.
pub const MAX_PAD_LABEL_LEN: usize = 48;

/// Session token length in bytes.
pub const TOKEN_LEN: usize = 32;
/// Client and server handshake nonce length in bytes.
pub const NONCE_LEN: usize = 16;
/// Uncompressed SEC1 P-256 public key length in bytes.
pub const PUBLIC_KEY_LEN: usize = 65;
/// HMAC-SHA256 tag length in bytes.
pub const MAC_LEN: usize = 32;
/// AES-GCM authentication tag length in bytes.
pub const AEAD_TAG_LEN: usize = 16;

/// Engine sample rate in hertz.
pub const SAMPLE_RATE_HZ: u32 = 48_000;
/// Frames in one fixed protocol audio block (10 ms at 48 kHz).
pub const FRAMES_PER_BLOCK: usize = 480;
/// Bytes in one mono PCM16 block.
pub const PCM_BLOCK_BYTES: usize = FRAMES_PER_BLOCK * 2;

const COMMON_HEADER_LEN: usize = 6;
/// Length of a hello packet (header, nonce, public key, HMAC tag).
pub const HELLO_PACKET_LEN: usize = COMMON_HEADER_LEN + NONCE_LEN + PUBLIC_KEY_LEN + MAC_LEN;
/// Length of an accept packet (header, both nonces, public key, HMAC tag).
pub const ACCEPT_PACKET_LEN: usize = COMMON_HEADER_LEN + 2 * NONCE_LEN + PUBLIC_KEY_LEN + MAC_LEN;
/// Length of the authenticated header of a sealed packet.
pub const SEALED_HEADER_LEN: usize = COMMON_HEADER_LEN + 2 + 8;
/// Largest plaintext carried by a sealed packet.
pub const MAX_PAYLOAD_LEN: usize = 1024;
/// Largest valid packet.
pub const MAX_PACKET_LEN: usize = SEALED_HEADER_LEN + MAX_PAYLOAD_LEN + AEAD_TAG_LEN;

/// Validates the common packet header and returns the packet type byte.
///
/// # Errors
/// Returns [`ProtocolError::InvalidPacket`] when the packet is too short, has
/// invalid magic bytes or uses a different protocol version.
pub fn packet_type(packet: &[u8]) -> Result<u8, ProtocolError> {
    if packet.len() < COMMON_HEADER_LEN {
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

pub(crate) fn common_header(packet_type: u8) -> [u8; COMMON_HEADER_LEN] {
    let [a, b, c, d] = MAGIC;
    [a, b, c, d, PROTOCOL_VERSION, packet_type]
}
