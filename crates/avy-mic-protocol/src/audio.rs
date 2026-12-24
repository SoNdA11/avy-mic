//! Encrypted audio datagrams and replay protection.

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};

use crate::crypto::derive_client_to_server_key;
use crate::error::ProtocolError;
use crate::pcm::{decode_pcm16, encode_pcm16};
use crate::{
    AEAD_TAG_LEN, AUDIO_HEADER_LEN, AUDIO_PACKET_LEN, CODEC_PCM16, FRAMES_PER_BLOCK, MAGIC,
    PACKET_AUDIO, PCM_BLOCK_BYTES, PROTOCOL_VERSION,
};

const NONCE_LEN: usize = 12;
const HEADER_RESERVED: usize = 7;
const HEADER_SEQUENCE: usize = 8;
const HEADER_PAYLOAD_LEN: usize = 16;

/// Seals outgoing client-to-server audio blocks with AES-256-GCM.
#[derive(Clone)]
pub struct MediaSender {
    key: [u8; 32],
}

impl MediaSender {
    pub(crate) fn new(key: [u8; 32]) -> Self {
        Self { key }
    }

    /// Encodes and encrypts one fixed `f32` block for `sequence` (non-zero).
    ///
    /// # Errors
    /// Returns [`ProtocolError::InvalidPacket`] when `sequence` is zero or
    /// [`ProtocolError::KeyDerivation`] when the cipher cannot be initialized.
    pub fn seal_pcm_block(
        &self,
        sequence: u64,
        samples: &[f32; FRAMES_PER_BLOCK],
    ) -> Result<[u8; AUDIO_PACKET_LEN], ProtocolError> {
        let pcm = encode_pcm16(samples);
        self.seal_pcm_bytes(sequence, &pcm)
    }

    /// Encrypts raw PCM16 bytes for `sequence` (non-zero).
    ///
    /// # Errors
    /// Returns [`ProtocolError::InvalidPacket`] when `sequence` is zero or
    /// [`ProtocolError::KeyDerivation`] when the cipher cannot be initialized.
    pub fn seal_pcm_bytes(
        &self,
        sequence: u64,
        pcm: &[u8; PCM_BLOCK_BYTES],
    ) -> Result<[u8; AUDIO_PACKET_LEN], ProtocolError> {
        if sequence == 0 {
            return Err(ProtocolError::InvalidPacket(
                "audio sequence must be non-zero",
            ));
        }

        let mut header = [0_u8; AUDIO_HEADER_LEN];
        header[..4].copy_from_slice(&MAGIC);
        header[4] = PROTOCOL_VERSION;
        header[5] = PACKET_AUDIO;
        header[6] = CODEC_PCM16;
        header[HEADER_RESERVED] = 0;
        header[HEADER_SEQUENCE..HEADER_SEQUENCE + 8].copy_from_slice(&sequence.to_be_bytes());
        header[HEADER_PAYLOAD_LEN..HEADER_PAYLOAD_LEN + 2]
            .copy_from_slice(&(PCM_BLOCK_BYTES as u16).to_be_bytes());

        let cipher =
            Aes256Gcm::new_from_slice(&self.key).map_err(|_| ProtocolError::KeyDerivation)?;
        let nonce_bytes = nonce_for_sequence(sequence);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ciphertext = cipher
            .encrypt(
                nonce,
                Payload {
                    msg: pcm,
                    aad: &header,
                },
            )
            .map_err(|_| ProtocolError::KeyDerivation)?;
        if ciphertext.len() != PCM_BLOCK_BYTES + AEAD_TAG_LEN {
            return Err(ProtocolError::KeyDerivation);
        }

        let mut packet = [0_u8; AUDIO_PACKET_LEN];
        packet[..AUDIO_HEADER_LEN].copy_from_slice(&header);
        packet[AUDIO_HEADER_LEN..].copy_from_slice(&ciphertext);
        Ok(packet)
    }
}

/// One decrypted audio block received from a client.
#[derive(Debug, Clone, PartialEq)]
pub struct ReceivedBlock {
    /// Monotonically increasing sender sequence number.
    pub sequence: u64,
    /// Decoded mono `f32` samples.
    pub samples: [f32; FRAMES_PER_BLOCK],
}

/// Decrypts and authenticates client-to-server audio blocks.
///
/// Replayed or stale sequence numbers are rejected with
/// [`ProtocolError::ReplayedPacket`]. The replay window accepts out-of-order
/// packets within 64 sequence numbers of the highest authenticated sequence.
pub struct MediaReceiver {
    key: [u8; 32],
    replay: ReplayWindow,
}

impl MediaReceiver {
    pub(crate) fn new(key: [u8; 32]) -> Self {
        Self {
            key,
            replay: ReplayWindow::default(),
        }
    }

    /// Creates a receiver for tests or custom session setups from a token and
    /// handshake nonces.
    ///
    /// # Errors
    /// Returns [`ProtocolError::KeyDerivation`] when the key cannot be derived.
    pub fn from_token_and_nonces(
        token: &[u8; 32],
        client_nonce: &[u8; 16],
        server_nonce: &[u8; 16],
    ) -> Result<Self, ProtocolError> {
        let key = derive_client_to_server_key(token, client_nonce, server_nonce)?;
        Ok(Self::new(key))
    }

    /// Authenticates, decrypts and decodes one audio datagram.
    ///
    /// # Errors
    /// Returns [`ProtocolError::InvalidPacket`] for a malformed header or
    /// length, [`ProtocolError::AuthenticationFailed`] when the GCM tag does
    /// not verify, and [`ProtocolError::ReplayedPacket`] for duplicate or stale
    /// sequence numbers.
    pub fn open_pcm_block(&mut self, packet: &[u8]) -> Result<ReceivedBlock, ProtocolError> {
        if packet.len() != AUDIO_PACKET_LEN {
            return Err(ProtocolError::InvalidPacket(
                "unexpected audio packet length",
            ));
        }
        if !packet.starts_with(&MAGIC) {
            return Err(ProtocolError::InvalidPacket("bad magic"));
        }
        if packet[4] != PROTOCOL_VERSION {
            return Err(ProtocolError::InvalidPacket("unsupported version"));
        }
        if packet[5] != PACKET_AUDIO {
            return Err(ProtocolError::InvalidPacket("unexpected packet type"));
        }
        if packet[6] != CODEC_PCM16 {
            return Err(ProtocolError::InvalidPacket("unsupported codec"));
        }
        if packet[HEADER_RESERVED] != 0 {
            return Err(ProtocolError::InvalidPacket(
                "reserved header field is non-zero",
            ));
        }
        if u16::from_be_bytes([packet[HEADER_PAYLOAD_LEN], packet[HEADER_PAYLOAD_LEN + 1]])
            != PCM_BLOCK_BYTES as u16
        {
            return Err(ProtocolError::InvalidPacket(
                "payload length does not match PCM16 block",
            ));
        }
        let sequence = u64::from_be_bytes(
            packet[HEADER_SEQUENCE..HEADER_SEQUENCE + 8]
                .try_into()
                .map_err(|_| ProtocolError::InvalidPacket("invalid sequence field"))?,
        );
        if sequence == 0 {
            return Err(ProtocolError::InvalidPacket(
                "audio sequence must be non-zero",
            ));
        }

        let header = &packet[..AUDIO_HEADER_LEN];
        let ciphertext = &packet[AUDIO_HEADER_LEN..];
        let cipher =
            Aes256Gcm::new_from_slice(&self.key).map_err(|_| ProtocolError::KeyDerivation)?;
        let nonce_bytes = nonce_for_sequence(sequence);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let plaintext = cipher
            .decrypt(
                nonce,
                Payload {
                    msg: ciphertext,
                    aad: header,
                },
            )
            .map_err(|_| ProtocolError::AuthenticationFailed)?;
        let pcm: [u8; PCM_BLOCK_BYTES] = plaintext
            .try_into()
            .map_err(|_| ProtocolError::InvalidPacket("unexpected decrypted length"))?;

        if !self.replay.accept(sequence) {
            return Err(ProtocolError::ReplayedPacket);
        }

        Ok(ReceivedBlock {
            sequence,
            samples: decode_pcm16(&pcm),
        })
    }
}

fn nonce_for_sequence(sequence: u64) -> [u8; NONCE_LEN] {
    let mut nonce = [0_u8; NONCE_LEN];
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
            if shift >= 64 {
                self.seen = 0;
            } else {
                self.seen = self.seen.wrapping_shl(shift as u32);
            }
            self.seen |= 1;
            self.highest = sequence;
            true
        } else {
            let distance = self.highest - sequence;
            if distance >= 64 {
                return false;
            }
            let bit = 1_u64 << distance;
            if self.seen & bit != 0 {
                return false;
            }
            self.seen |= bit;
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sender_receiver() -> (MediaSender, MediaReceiver, [f32; FRAMES_PER_BLOCK]) {
        let token = [7_u8; 32];
        let client_nonce = [1_u8; 16];
        let server_nonce = [2_u8; 16];
        let key = derive_client_to_server_key(&token, &client_nonce, &server_nonce).unwrap();
        let sender = MediaSender::new(key);
        let receiver =
            MediaReceiver::from_token_and_nonces(&token, &client_nonce, &server_nonce).unwrap();
        let mut samples = [0.0_f32; FRAMES_PER_BLOCK];
        for (index, sample) in samples.iter_mut().enumerate() {
            *sample = ((index % 100) as f32 - 50.0) / 100.0;
        }
        (sender, receiver, samples)
    }

    #[test]
    fn seals_and_opens_audio_with_sequence() {
        let (sender, mut receiver, samples) = sender_receiver();
        let packet = sender.seal_pcm_block(1, &samples).unwrap();
        assert_eq!(packet.len(), AUDIO_PACKET_LEN);
        let block = receiver.open_pcm_block(&packet).unwrap();
        assert_eq!(block.sequence, 1);
        assert_eq!(block.samples, decode_pcm16(&encode_pcm16(&samples)));
    }

    #[test]
    fn rejects_tampering_and_wrong_key() {
        let (sender, mut receiver, samples) = sender_receiver();
        let mut packet = sender.seal_pcm_block(1, &samples).unwrap();
        packet[50] ^= 0x01;
        assert_eq!(
            receiver.open_pcm_block(&packet),
            Err(ProtocolError::AuthenticationFailed)
        );

        let other_sender = MediaSender::new([9_u8; 32]);
        let packet = other_sender.seal_pcm_block(1, &samples).unwrap();
        assert_eq!(
            receiver.open_pcm_block(&packet),
            Err(ProtocolError::AuthenticationFailed)
        );
    }

    #[test]
    fn rejects_frame_header_tampering() {
        let (sender, mut receiver, samples) = sender_receiver();
        let mut packet = sender.seal_pcm_block(1, &samples).unwrap();
        packet[HEADER_RESERVED] = 1;
        assert!(matches!(
            receiver.open_pcm_block(&packet),
            Err(ProtocolError::InvalidPacket(_))
        ));

        let mut packet = sender.seal_pcm_block(2, &samples).unwrap();
        packet[HEADER_SEQUENCE + 7] ^= 0x01;
        assert!(matches!(
            receiver.open_pcm_block(&packet),
            Err(ProtocolError::InvalidPacket(_) | ProtocolError::AuthenticationFailed)
        ));
    }

    #[test]
    fn rejects_duplicate_and_stale_sequences_but_allows_reordering() {
        let (sender, mut receiver, samples) = sender_receiver();
        let packet_10 = sender.seal_pcm_block(10, &samples).unwrap();
        let packet_9 = sender.seal_pcm_block(9, &samples).unwrap();
        let packet_80 = sender.seal_pcm_block(80, &samples).unwrap();
        let packet_1 = sender.seal_pcm_block(1, &samples).unwrap();

        assert_eq!(receiver.open_pcm_block(&packet_10).unwrap().sequence, 10);
        assert_eq!(receiver.open_pcm_block(&packet_9).unwrap().sequence, 9);
        assert_eq!(
            receiver.open_pcm_block(&packet_9),
            Err(ProtocolError::ReplayedPacket)
        );
        // Distance 79 from 80 is outside the 64-entry window.
        assert_eq!(receiver.open_pcm_block(&packet_80).unwrap().sequence, 80);
        assert_eq!(
            receiver.open_pcm_block(&packet_1),
            Err(ProtocolError::ReplayedPacket)
        );
    }

    #[test]
    fn rejects_zero_sequence_and_malformed_lengths() {
        let (sender, mut receiver, samples) = sender_receiver();
        assert!(matches!(
            sender.seal_pcm_block(0, &samples),
            Err(ProtocolError::InvalidPacket(_))
        ));
        let packet = sender.seal_pcm_block(1, &samples).unwrap();
        assert!(matches!(
            receiver.open_pcm_block(&packet[..packet.len() - 1]),
            Err(ProtocolError::InvalidPacket(_))
        ));
    }
}
