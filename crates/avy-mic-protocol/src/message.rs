//! Payloads of control and server messages.

use crate::error::ProtocolError;
use crate::{MAX_PAD_ID_LEN, MAX_PAD_LABEL_LEN, MAX_PAYLOAD_LEN};

const STATUS: u8 = 1;
const CONTROL_ACK: u8 = 2;
const PADS: u8 = 3;

/// Soundboard action requested by the client; encoded in the packet kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ControlAction {
    /// Start or restart a pad.
    Play = 1,
    /// Stop a pad.
    Stop = 2,
    /// Stop every pad.
    StopAll = 3,
}

/// Soundboard control message sent by the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlMessage {
    /// Requested action.
    pub action: ControlAction,
    /// Target pad; empty for [`ControlAction::StopAll`].
    pub pad_id: String,
}

impl ControlMessage {
    /// Returns the packet kind and payload.
    ///
    /// # Errors
    /// Returns [`ProtocolError::InvalidPacket`] when the pad id is too long.
    pub fn encode(&self) -> Result<(u8, Vec<u8>), ProtocolError> {
        if self.pad_id.len() > MAX_PAD_ID_LEN {
            return Err(ProtocolError::InvalidPacket("pad id is too long"));
        }
        Ok((self.action as u8, self.pad_id.as_bytes().to_vec()))
    }

    /// Parses an authenticated packet kind and payload.
    ///
    /// # Errors
    /// Returns [`ProtocolError::InvalidPacket`] for unknown actions and
    /// invalid pad identifiers.
    pub fn decode(kind: u8, payload: &[u8]) -> Result<Self, ProtocolError> {
        let action = match kind {
            1 => ControlAction::Play,
            2 => ControlAction::Stop,
            3 => ControlAction::StopAll,
            _ => return Err(ProtocolError::InvalidPacket("unknown control action")),
        };
        if payload.len() > MAX_PAD_ID_LEN {
            return Err(ProtocolError::InvalidPacket("pad id is too long"));
        }
        let pad_id = std::str::from_utf8(payload)
            .map_err(|_| ProtocolError::InvalidPacket("pad id is not UTF-8"))?
            .to_owned();
        Ok(Self { action, pad_id })
    }
}

/// Pad advertised to the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PadInfo {
    /// Stable identifier used in control messages.
    pub id: String,
    /// Human-readable label.
    pub label: String,
}

/// Message sent by the server on the encrypted return channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerMessage {
    /// Periodic liveness signal with recent reception quality.
    Status {
        /// Highest audio sequence received.
        highest_sequence: u64,
        /// Packets lost in the last reporting interval, per thousand.
        loss_permille: u16,
    },
    /// Confirms that the control packet with this sequence was handled.
    ControlAck {
        /// Acknowledged control sequence.
        sequence: u64,
    },
    /// Soundboard pads currently available.
    Pads(Vec<PadInfo>),
}

impl ServerMessage {
    /// Returns the packet kind and payload.
    ///
    /// Pads that do not fit in one packet are omitted and long labels are
    /// shortened at a character boundary.
    pub fn encode(&self) -> (u8, Vec<u8>) {
        match self {
            Self::Status {
                highest_sequence,
                loss_permille,
            } => {
                let mut payload = highest_sequence.to_be_bytes().to_vec();
                payload.extend_from_slice(&loss_permille.to_be_bytes());
                (STATUS, payload)
            }
            Self::ControlAck { sequence } => (CONTROL_ACK, sequence.to_be_bytes().to_vec()),
            Self::Pads(pads) => {
                let mut payload = Vec::new();
                for pad in pads {
                    let label = truncate(&pad.label, MAX_PAD_LABEL_LEN);
                    let len = 2 + pad.id.len() + label.len();
                    if pad.id.len() > MAX_PAD_ID_LEN || payload.len() + len > MAX_PAYLOAD_LEN {
                        continue;
                    }
                    for field in [pad.id.as_str(), label] {
                        // Both lengths are bounded well below 256 above.
                        payload.push(field.len() as u8);
                        payload.extend_from_slice(field.as_bytes());
                    }
                }
                (PADS, payload)
            }
        }
    }

    /// Parses an authenticated packet kind and payload.
    ///
    /// # Errors
    /// Returns [`ProtocolError::InvalidPacket`] for unknown or malformed
    /// messages.
    pub fn decode(kind: u8, payload: &[u8]) -> Result<Self, ProtocolError> {
        const MALFORMED: ProtocolError = ProtocolError::InvalidPacket("malformed server message");
        match (kind, payload.len()) {
            (STATUS, 10) => {
                let (sequence, loss) = payload.split_at(8);
                Ok(Self::Status {
                    highest_sequence: u64::from_be_bytes(
                        sequence.try_into().map_err(|_| MALFORMED)?,
                    ),
                    loss_permille: u16::from_be_bytes(loss.try_into().map_err(|_| MALFORMED)?),
                })
            }
            (CONTROL_ACK, 8) => Ok(Self::ControlAck {
                sequence: u64::from_be_bytes(payload.try_into().map_err(|_| MALFORMED)?),
            }),
            (PADS, _) => {
                let mut rest = payload;
                let mut field = || -> Result<String, ProtocolError> {
                    let (&len, tail) = rest.split_first().ok_or(MALFORMED)?;
                    let (text, tail) = tail.split_at_checked(len.into()).ok_or(MALFORMED)?;
                    rest = tail;
                    String::from_utf8(text.to_vec()).map_err(|_| MALFORMED)
                };
                let mut pads = Vec::new();
                let mut consumed = 0;
                while consumed < payload.len() {
                    let pad = PadInfo {
                        id: field()?,
                        label: field()?,
                    };
                    consumed += 2 + pad.id.len() + pad.label.len();
                    pads.push(pad);
                }
                Ok(Self::Pads(pads))
            }
            _ => Err(MALFORMED),
        }
    }
}

fn truncate(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_round_trips_and_rejects_bad_input() {
        let message = ControlMessage {
            action: ControlAction::Play,
            pad_id: "aplauso".into(),
        };
        let (kind, payload) = message.encode().unwrap();
        assert_eq!(ControlMessage::decode(kind, &payload).unwrap(), message);
        assert!(ControlMessage::decode(9, b"a").is_err());
        assert!(ControlMessage::decode(1, &[0xff]).is_err());
        assert!(ControlMessage::decode(1, &[b'a'; MAX_PAD_ID_LEN + 1]).is_err());
        let long = ControlMessage {
            action: ControlAction::Stop,
            pad_id: "x".repeat(MAX_PAD_ID_LEN + 1),
        };
        assert!(long.encode().is_err());
    }

    #[test]
    fn server_messages_round_trip() {
        let pads = vec![
            PadInfo {
                id: "a".into(),
                label: "Olá 👋".into(),
            },
            PadInfo {
                id: "b".into(),
                label: String::new(),
            },
        ];
        for message in [
            ServerMessage::Status {
                highest_sequence: 9,
                loss_permille: 25,
            },
            ServerMessage::ControlAck { sequence: 3 },
            ServerMessage::Pads(pads),
            ServerMessage::Pads(Vec::new()),
        ] {
            let (kind, payload) = message.encode();
            assert_eq!(ServerMessage::decode(kind, &payload).unwrap(), message);
        }
    }

    #[test]
    fn pad_list_is_bounded_and_malformed_lists_are_rejected() {
        let pads = (0..100)
            .map(|index| PadInfo {
                id: format!("pad{index}"),
                label: "é".repeat(60),
            })
            .collect();
        let (kind, payload) = ServerMessage::Pads(pads).encode();
        assert!(payload.len() <= MAX_PAYLOAD_LEN);
        assert!(matches!(
            ServerMessage::decode(kind, &payload),
            Ok(ServerMessage::Pads(pads)) if !pads.is_empty()
        ));
        for payload in [&[5, b'a'][..], &[1, b'a'], &[1, 0xff, 0]] {
            assert!(ServerMessage::decode(PADS, payload).is_err());
        }
        assert!(ServerMessage::decode(STATUS, &[0; 3]).is_err());
    }
}
