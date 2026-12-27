//! Bidirectional sealed packets with per-type replay protection.

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};

use crate::crypto::SessionKeys;
use crate::error::ProtocolError;
use crate::{
    AEAD_TAG_LEN, COMMON_HEADER_LEN, MAX_PAYLOAD_LEN, PACKET_AUDIO, PACKET_CONTROL, PACKET_SERVER,
    SEALED_HEADER_LEN, common_header, packet_type,
};

const KIND: usize = COMMON_HEADER_LEN;
const RESERVED: usize = KIND + 1;
const SEQUENCE: usize = RESERVED + 1;

/// Authenticated and decrypted packet contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    /// Packet type (`PACKET_AUDIO`, `PACKET_CONTROL` or `PACKET_SERVER`).
    pub packet_type: u8,
    /// Type-specific discriminator: codec, control action or message kind.
    pub kind: u8,
    /// Sequence number within the packet type.
    pub sequence: u64,
    /// Decrypted payload.
    pub payload: Vec<u8>,
}

/// One endpoint of an established session.
///
/// Every packet type has its own sequence space and nonce domain. Callers must
/// never seal two different payloads with the same type and sequence.
pub struct SecureChannel {
    seal: Aes256Gcm,
    open: Aes256Gcm,
    audio: ReplayWindow,
    control: ReplayWindow,
    server: ReplayWindow,
}

impl SecureChannel {
    pub(crate) fn client(keys: &SessionKeys) -> Result<Self, ProtocolError> {
        Self::new(&keys.client_to_server, &keys.server_to_client)
    }

    pub(crate) fn server(keys: &SessionKeys) -> Result<Self, ProtocolError> {
        Self::new(&keys.server_to_client, &keys.client_to_server)
    }

    fn new(seal: &[u8; 32], open: &[u8; 32]) -> Result<Self, ProtocolError> {
        let cipher = |key: &[u8; 32]| {
            Aes256Gcm::new_from_slice(key).map_err(|_| ProtocolError::KeyDerivation)
        };
        Ok(Self {
            seal: cipher(seal)?,
            open: cipher(open)?,
            audio: ReplayWindow::default(),
            control: ReplayWindow::default(),
            server: ReplayWindow::default(),
        })
    }

    /// Encrypts one packet for `sequence` (non-zero, unique per packet type).
    ///
    /// # Errors
    /// Returns [`ProtocolError::InvalidPacket`] for a zero sequence, an
    /// unsealable packet type or an oversized payload.
    pub fn seal(
        &self,
        packet_type: u8,
        kind: u8,
        sequence: u64,
        payload: &[u8],
    ) -> Result<Vec<u8>, ProtocolError> {
        if sequence == 0 {
            return Err(ProtocolError::InvalidPacket("sequence must be non-zero"));
        }
        if payload.len() > MAX_PAYLOAD_LEN {
            return Err(ProtocolError::InvalidPacket("payload is too large"));
        }
        if !matches!(packet_type, PACKET_AUDIO | PACKET_CONTROL | PACKET_SERVER) {
            return Err(ProtocolError::InvalidPacket("packet type is not sealed"));
        }
        let mut header = [0_u8; SEALED_HEADER_LEN];
        header[..COMMON_HEADER_LEN].copy_from_slice(&common_header(packet_type));
        header[KIND] = kind;
        header[SEQUENCE..].copy_from_slice(&sequence.to_be_bytes());
        let ciphertext = self
            .seal
            .encrypt(
                Nonce::from_slice(&nonce(packet_type, sequence)),
                Payload {
                    msg: payload,
                    aad: &header,
                },
            )
            .map_err(|_| ProtocolError::InvalidPacket("payload cannot be encrypted"))?;
        let mut packet = Vec::with_capacity(SEALED_HEADER_LEN + ciphertext.len());
        packet.extend_from_slice(&header);
        packet.extend_from_slice(&ciphertext);
        Ok(packet)
    }

    /// Authenticates and decrypts one packet from the other endpoint.
    ///
    /// # Errors
    /// Returns [`ProtocolError::InvalidPacket`] for malformed packets,
    /// [`ProtocolError::AuthenticationFailed`] when the tag does not verify and
    /// [`ProtocolError::ReplayedPacket`] for an authentic packet that was
    /// already accepted or is older than the replay window.
    pub fn open(&mut self, packet: &[u8]) -> Result<Opened, ProtocolError> {
        let packet_type = packet_type(packet)?;
        if packet.len() < SEALED_HEADER_LEN + AEAD_TAG_LEN {
            return Err(ProtocolError::InvalidPacket("sealed packet is truncated"));
        }
        let window = match packet_type {
            PACKET_AUDIO => &mut self.audio,
            PACKET_CONTROL => &mut self.control,
            PACKET_SERVER => &mut self.server,
            _ => return Err(ProtocolError::InvalidPacket("packet type is not sealed")),
        };
        let (header, ciphertext) = packet.split_at(SEALED_HEADER_LEN);
        if header[RESERVED] != 0 {
            return Err(ProtocolError::InvalidPacket("reserved field is non-zero"));
        }
        let mut sequence = [0_u8; 8];
        sequence.copy_from_slice(&header[SEQUENCE..]);
        let sequence = u64::from_be_bytes(sequence);
        if sequence == 0 {
            return Err(ProtocolError::InvalidPacket("sequence must be non-zero"));
        }
        let payload = self
            .open
            .decrypt(
                Nonce::from_slice(&nonce(packet_type, sequence)),
                Payload {
                    msg: ciphertext,
                    aad: header,
                },
            )
            .map_err(|_| ProtocolError::AuthenticationFailed)?;
        if !window.accept(sequence) {
            return Err(ProtocolError::ReplayedPacket { sequence });
        }
        Ok(Opened {
            packet_type,
            kind: header[KIND],
            sequence,
            payload,
        })
    }
}

fn nonce(packet_type: u8, sequence: u64) -> [u8; 12] {
    let mut nonce = [0_u8; 12];
    nonce[3] = packet_type;
    nonce[4..].copy_from_slice(&sequence.to_be_bytes());
    nonce
}

/// 64-entry sliding replay window updated only after authentication succeeds.
#[derive(Debug, Default)]
struct ReplayWindow {
    highest: u64,
    seen: u64,
}

impl ReplayWindow {
    fn accept(&mut self, sequence: u64) -> bool {
        if sequence > self.highest {
            let shift = sequence - self.highest;
            self.seen = if shift >= 64 { 0 } else { self.seen << shift };
            self.seen |= 1;
            self.highest = sequence;
            return true;
        }
        let distance = self.highest - sequence;
        if distance >= 64 || self.seen & (1 << distance) != 0 {
            return false;
        }
        self.seen |= 1 << distance;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CODEC_OPUS, MAX_PACKET_LEN};

    fn pair() -> (SecureChannel, SecureChannel) {
        let keys = SessionKeys {
            client_to_server: [1; 32],
            server_to_client: [2; 32],
        };
        (
            SecureChannel::client(&keys).unwrap(),
            SecureChannel::server(&keys).unwrap(),
        )
    }

    #[test]
    fn round_trips_empty_and_maximum_payloads() {
        let (client, mut server) = pair();
        for (sequence, len) in [(1, 0), (2, MAX_PAYLOAD_LEN)] {
            let payload = vec![0xa5; len];
            let packet = client
                .seal(PACKET_AUDIO, CODEC_OPUS, sequence, &payload)
                .unwrap();
            assert!(packet.len() <= MAX_PACKET_LEN);
            let opened = server.open(&packet).unwrap();
            assert_eq!(opened.kind, CODEC_OPUS);
            assert_eq!(opened.sequence, sequence);
            assert_eq!(opened.payload, payload);
        }
        assert!(
            client
                .seal(PACKET_AUDIO, 0, 3, &[0; MAX_PAYLOAD_LEN + 1])
                .is_err()
        );
        assert!(client.seal(PACKET_AUDIO, 0, 0, &[]).is_err());
        assert!(client.seal(crate::PACKET_HELLO, 0, 1, &[]).is_err());
    }

    #[test]
    fn detects_tampering_of_every_byte_and_truncation() {
        let (client, mut server) = pair();
        let packet = client.seal(PACKET_CONTROL, 1, 7, b"pad1").unwrap();
        for index in 0..packet.len() {
            let mut tampered = packet.clone();
            tampered[index] ^= 1;
            assert!(server.open(&tampered).is_err(), "byte {index}");
        }
        for len in 0..packet.len() {
            assert!(server.open(&packet[..len]).is_err(), "length {len}");
        }
        assert!(server.open(&packet).is_ok());
    }

    #[test]
    fn replay_window_is_per_type_and_allows_reordering() {
        let (client, mut server) = pair();
        let audio = |sequence| client.seal(PACKET_AUDIO, 0, sequence, &[]).unwrap();
        assert!(server.open(&audio(70)).is_ok());
        assert!(server.open(&audio(68)).is_ok());
        assert_eq!(
            server.open(&audio(68)).err(),
            Some(ProtocolError::ReplayedPacket { sequence: 68 })
        );
        assert!(server.open(&audio(7)).is_ok());
        assert!(server.open(&audio(6)).is_err());
        assert!(server.open(&audio(500)).is_ok());
        assert!(server.open(&audio(70)).is_err());
        let control = client.seal(PACKET_CONTROL, 1, 1, &[]).unwrap();
        assert!(server.open(&control).is_ok());
    }
}
