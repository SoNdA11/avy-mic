//! Soundboard control messages (protocol v1 extension, unauthenticated PoC).

use crate::{MAGIC, PACKET_CONTROL, PROTOCOL_VERSION};

/// A soundboard control message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlMessage {
    /// Pad identifier to act on.
    pub pad_id: String,
    /// Action: play, stop, or stop all.
    pub action: u8,
}

impl ControlMessage {
    /// Encode into a fixed control packet (magic, version, type, length, pad_id, action).
    pub fn encode(&self) -> Vec<u8> {
        let pad_bytes = self.pad_id.as_bytes();
        let len = pad_bytes.len().min(64);
        let mut out = Vec::with_capacity(4 + 1 + 1 + 2 + len + 1);
        out.extend_from_slice(&MAGIC);
        out.push(PROTOCOL_VERSION);
        out.push(PACKET_CONTROL);
        out.extend_from_slice(&(len as u16).to_be_bytes());
        out.extend_from_slice(&pad_bytes[..len]);
        out.push(self.action);
        out
    }

    /// Decode a control packet.
    pub fn decode(packet: &[u8]) -> Option<Self> {
        if packet.len() < 4 + 1 + 1 + 2 + 1 {
            return None;
        }
        if packet[..4] != MAGIC {
            return None;
        }
        if packet[4] != PROTOCOL_VERSION {
            return None;
        }
        if packet[5] != PACKET_CONTROL {
            return None;
        }
        let len = u16::from_be_bytes([packet[6], packet[7]]) as usize;
        if packet.len() < 8 + len + 1 {
            return None;
        }
        let pad_id = String::from_utf8_lossy(&packet[8..8 + len]).to_string();
        let action = packet[8 + len];
        Some(Self { pad_id, action })
    }
}
