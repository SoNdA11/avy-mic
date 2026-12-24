//! Token-authenticated hello/accept handshake.

use crate::audio::{MediaReceiver, MediaSender};
use crate::crypto::{
    accept_tag, derive_auth_key, derive_client_to_server_key, hello_tag, random_bytes,
    verify_accept_tag, verify_hello_tag,
};
use crate::error::ProtocolError;
use crate::{
    ACCEPT_PACKET_LEN, CLIENT_NONCE_LEN, HELLO_PACKET_LEN, MAC_LEN, MAGIC, PACKET_ACCEPT,
    PACKET_HELLO, PROTOCOL_VERSION, SERVER_NONCE_LEN, SessionToken,
};

const CLIENT_NONCE_OFFSET: usize = 6;
const SERVER_NONCE_OFFSET: usize = CLIENT_NONCE_OFFSET + CLIENT_NONCE_LEN;
const ACCEPT_NONCE_END: usize = SERVER_NONCE_OFFSET + SERVER_NONCE_LEN;
const ACCEPT_TAG_OFFSET: usize = ACCEPT_NONCE_END;
const HELLO_TAG_OFFSET: usize = CLIENT_NONCE_OFFSET + CLIENT_NONCE_LEN;

/// Client side of the handshake before the server response is accepted.
pub struct ClientHandshake {
    token: SessionToken,
    client_nonce: [u8; CLIENT_NONCE_LEN],
}

impl ClientHandshake {
    /// Starts a handshake with a random client nonce.
    ///
    /// # Errors
    /// Returns [`ProtocolError::RandomUnavailable`] when the random source
    /// fails.
    pub fn new(token: SessionToken) -> Result<Self, ProtocolError> {
        let client_nonce = random_bytes()?;
        Ok(Self {
            token,
            client_nonce,
        })
    }

    /// Starts a handshake with a caller-provided client nonce.
    pub fn with_nonce(token: SessionToken, client_nonce: [u8; CLIENT_NONCE_LEN]) -> Self {
        Self {
            token,
            client_nonce,
        }
    }

    /// Returns the client nonce sent in the hello packet.
    pub fn client_nonce(&self) -> &[u8; CLIENT_NONCE_LEN] {
        &self.client_nonce
    }

    /// Builds the hello packet for this handshake.
    ///
    /// # Errors
    /// Returns [`ProtocolError::KeyDerivation`] when the MAC cannot be built.
    pub fn hello_packet(&self) -> Result<[u8; HELLO_PACKET_LEN], ProtocolError> {
        let auth_key = derive_auth_key(self.token.as_bytes())?;
        let tag = hello_tag(&auth_key, &self.client_nonce)?;
        let mut packet = [0_u8; HELLO_PACKET_LEN];
        packet[..4].copy_from_slice(&MAGIC);
        packet[4] = PROTOCOL_VERSION;
        packet[5] = PACKET_HELLO;
        packet[CLIENT_NONCE_OFFSET..HELLO_TAG_OFFSET].copy_from_slice(&self.client_nonce);
        packet[HELLO_TAG_OFFSET..].copy_from_slice(&tag);
        Ok(packet)
    }

    /// Verifies a server accept packet and derives the media sender key.
    ///
    /// # Errors
    /// Returns [`ProtocolError::InvalidPacket`] for a malformed or mismatched
    /// accept packet, [`ProtocolError::AuthenticationFailed`] when the HMAC
    /// tag does not verify, and [`ProtocolError::KeyDerivation`] when key
    /// derivation fails.
    pub fn accept(&self, packet: &[u8]) -> Result<MediaSender, ProtocolError> {
        if packet.len() != ACCEPT_PACKET_LEN {
            return Err(ProtocolError::InvalidPacket(
                "unexpected accept packet length",
            ));
        }
        if !packet.starts_with(&MAGIC) {
            return Err(ProtocolError::InvalidPacket("bad magic"));
        }
        if packet[4] != PROTOCOL_VERSION {
            return Err(ProtocolError::InvalidPacket("unsupported version"));
        }
        if packet[5] != PACKET_ACCEPT {
            return Err(ProtocolError::InvalidPacket("unexpected packet type"));
        }

        let client_nonce: [u8; CLIENT_NONCE_LEN] = packet[CLIENT_NONCE_OFFSET..SERVER_NONCE_OFFSET]
            .try_into()
            .map_err(|_| ProtocolError::InvalidPacket("invalid client nonce field"))?;
        if client_nonce != self.client_nonce {
            return Err(ProtocolError::InvalidPacket(
                "client nonce does not match hello",
            ));
        }
        let server_nonce: [u8; SERVER_NONCE_LEN] = packet[SERVER_NONCE_OFFSET..ACCEPT_NONCE_END]
            .try_into()
            .map_err(|_| ProtocolError::InvalidPacket("invalid server nonce field"))?;
        let tag = &packet[ACCEPT_TAG_OFFSET..ACCEPT_TAG_OFFSET + MAC_LEN];

        let auth_key = derive_auth_key(self.token.as_bytes())?;
        verify_accept_tag(&auth_key, &client_nonce, &server_nonce, tag)?;
        let key = derive_client_to_server_key(self.token.as_bytes(), &client_nonce, &server_nonce)?;
        Ok(MediaSender::new(key))
    }
}

/// Server side of the handshake that validates hello packets.
pub struct ServerHandshake {
    token: SessionToken,
}

impl ServerHandshake {
    /// Creates a server handshake for the given token.
    pub fn new(token: SessionToken) -> Self {
        Self { token }
    }

    /// Validates a hello packet and produces the accept response plus the
    /// media receiver for the new session.
    ///
    /// # Errors
    /// Returns [`ProtocolError::InvalidPacket`] for a malformed hello,
    /// [`ProtocolError::AuthenticationFailed`] when the token MAC does not
    /// verify, [`ProtocolError::RandomUnavailable`] when the server nonce
    /// cannot be generated, and [`ProtocolError::KeyDerivation`] when keys
    /// cannot be derived.
    pub fn accept_hello(&self, packet: &[u8]) -> Result<ServerAcceptance, ProtocolError> {
        if packet.len() != HELLO_PACKET_LEN {
            return Err(ProtocolError::InvalidPacket(
                "unexpected hello packet length",
            ));
        }
        if !packet.starts_with(&MAGIC) {
            return Err(ProtocolError::InvalidPacket("bad magic"));
        }
        if packet[4] != PROTOCOL_VERSION {
            return Err(ProtocolError::InvalidPacket("unsupported version"));
        }
        if packet[5] != PACKET_HELLO {
            return Err(ProtocolError::InvalidPacket("unexpected packet type"));
        }

        let client_nonce: [u8; CLIENT_NONCE_LEN] = packet[CLIENT_NONCE_OFFSET..HELLO_TAG_OFFSET]
            .try_into()
            .map_err(|_| ProtocolError::InvalidPacket("invalid client nonce field"))?;
        let tag = &packet[HELLO_TAG_OFFSET..HELLO_TAG_OFFSET + MAC_LEN];
        let auth_key = derive_auth_key(self.token.as_bytes())?;
        verify_hello_tag(&auth_key, &client_nonce, tag)?;

        let server_nonce: [u8; SERVER_NONCE_LEN] = random_bytes()?;
        let accept_mac = accept_tag(&auth_key, &client_nonce, &server_nonce)?;
        let mut accept_packet = [0_u8; ACCEPT_PACKET_LEN];
        accept_packet[..4].copy_from_slice(&MAGIC);
        accept_packet[4] = PROTOCOL_VERSION;
        accept_packet[5] = PACKET_ACCEPT;
        accept_packet[CLIENT_NONCE_OFFSET..SERVER_NONCE_OFFSET].copy_from_slice(&client_nonce);
        accept_packet[SERVER_NONCE_OFFSET..ACCEPT_NONCE_END].copy_from_slice(&server_nonce);
        accept_packet[ACCEPT_TAG_OFFSET..].copy_from_slice(&accept_mac);

        let key = derive_client_to_server_key(self.token.as_bytes(), &client_nonce, &server_nonce)?;
        Ok(ServerAcceptance {
            accept_packet,
            receiver: MediaReceiver::new(key),
        })
    }
}

/// Valid handshake result for the server: response packet and media receiver.
pub struct ServerAcceptance {
    accept_packet: [u8; ACCEPT_PACKET_LEN],
    receiver: MediaReceiver,
}

impl ServerAcceptance {
    /// Returns the accept packet to send back to the client.
    pub fn accept_packet(&self) -> &[u8; ACCEPT_PACKET_LEN] {
        &self.accept_packet
    }

    /// Consumes the acceptance into its response packet and media receiver.
    pub fn into_parts(self) -> ([u8; ACCEPT_PACKET_LEN], MediaReceiver) {
        (self.accept_packet, self.receiver)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FRAMES_PER_BLOCK;

    fn token() -> SessionToken {
        SessionToken::from_bytes([0x42; 32])
    }

    #[test]
    fn handshake_establishes_matching_audio_keys() {
        let token = token();
        let client = ClientHandshake::new(token.clone()).unwrap();
        let hello = client.hello_packet().unwrap();
        let server = ServerHandshake::new(token);
        let acceptance = server.accept_hello(&hello).unwrap();
        let sender = client.accept(acceptance.accept_packet()).unwrap();
        let (_, mut receiver) = acceptance.into_parts();

        let samples = [0.25_f32; FRAMES_PER_BLOCK];
        let packet = sender.seal_pcm_block(1, &samples).unwrap();
        let block = receiver.open_pcm_block(&packet).unwrap();
        assert_eq!(block.sequence, 1);
        assert_eq!(
            block.samples,
            crate::decode_pcm16(&crate::encode_pcm16(&samples))
        );
    }

    #[test]
    fn rejects_wrong_token_and_tampered_handshake() {
        let client = ClientHandshake::new(token()).unwrap();
        let hello = client.hello_packet().unwrap();
        let wrong_server = ServerHandshake::new(SessionToken::from_bytes([0x43; 32]));
        assert_eq!(
            wrong_server.accept_hello(&hello).err(),
            Some(ProtocolError::AuthenticationFailed)
        );

        let server = ServerHandshake::new(token());
        let mut tampered = hello;
        tampered[HELLO_TAG_OFFSET] ^= 0x80;
        assert_eq!(
            server.accept_hello(&tampered).err(),
            Some(ProtocolError::AuthenticationFailed)
        );

        let acceptance = server.accept_hello(&hello).unwrap();
        let mut accept = *acceptance.accept_packet();
        accept[ACCEPT_TAG_OFFSET] ^= 0x80;
        assert_eq!(
            client.accept(&accept).err(),
            Some(ProtocolError::AuthenticationFailed)
        );
    }

    #[test]
    fn rejects_accept_for_another_client_nonce() {
        let token = token();
        let client = ClientHandshake::with_nonce(token.clone(), [1_u8; 16]);
        let other = ClientHandshake::with_nonce(token.clone(), [2_u8; 16]);
        let hello = other.hello_packet().unwrap();
        let acceptance = ServerHandshake::new(token).accept_hello(&hello).unwrap();
        assert!(matches!(
            client.accept(acceptance.accept_packet()),
            Err(ProtocolError::InvalidPacket(_))
        ));
    }

    #[test]
    fn rejects_malformed_handshake_packets() {
        let client = ClientHandshake::new(token()).unwrap();
        let hello = client.hello_packet().unwrap();
        let server = ServerHandshake::new(token());
        assert!(matches!(
            server.accept_hello(&hello[..hello.len() - 1]),
            Err(ProtocolError::InvalidPacket(_))
        ));
        let mut bad_version = hello;
        bad_version[4] = 2;
        assert!(matches!(
            server.accept_hello(&bad_version),
            Err(ProtocolError::InvalidPacket(_))
        ));
    }
}
