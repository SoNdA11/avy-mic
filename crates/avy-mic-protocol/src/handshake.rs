//! Token-authenticated ephemeral key agreement.

use std::fmt;

use p256::PublicKey;
use p256::ecdh::EphemeralSecret;
use p256::elliptic_curve::{Generate, sec1::ToSec1Point};

use crate::channel::SecureChannel;
use crate::crypto::{
    ACCEPT_LABEL, HELLO_LABEL, derive_auth_key, derive_session_keys, random_bytes,
    session_id_bytes, tag, verify_tag,
};
use crate::error::ProtocolError;
use crate::token::SessionToken;
use crate::{
    ACCEPT_PACKET_LEN, COMMON_HEADER_LEN, HELLO_PACKET_LEN, MAC_LEN, NONCE_LEN, PACKET_ACCEPT,
    PACKET_HELLO, PUBLIC_KEY_LEN, common_header, packet_type,
};

const CLIENT_NONCE: usize = COMMON_HEADER_LEN;
const HELLO_KEY: usize = CLIENT_NONCE + NONCE_LEN;
const HELLO_BODY_LEN: usize = HELLO_PACKET_LEN - MAC_LEN;
const SERVER_NONCE: usize = CLIENT_NONCE + NONCE_LEN;
const ACCEPT_KEY: usize = SERVER_NONCE + NONCE_LEN;
const ACCEPT_BODY_LEN: usize = ACCEPT_PACKET_LEN - MAC_LEN;

/// Diagnostic session identifier derived from both public nonces.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionId([u8; 8]);

impl SessionId {
    /// Returns the raw identifier bytes.
    pub const fn as_bytes(&self) -> &[u8; 8] {
        &self.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SessionId({self})")
    }
}

fn encode_public_key(secret: &EphemeralSecret) -> Result<[u8; PUBLIC_KEY_LEN], ProtocolError> {
    secret
        .public_key()
        .to_sec1_point(false)
        .as_bytes()
        .try_into()
        .map_err(|_| ProtocolError::KeyDerivation)
}

fn parse_public_key(bytes: &[u8]) -> Result<PublicKey, ProtocolError> {
    PublicKey::from_sec1_bytes(bytes)
        .map_err(|_| ProtocolError::InvalidPacket("invalid public key"))
}

fn read_nonce(packet: &[u8], offset: usize) -> Result<[u8; NONCE_LEN], ProtocolError> {
    packet
        .get(offset..offset + NONCE_LEN)
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(ProtocolError::InvalidPacket("truncated nonce"))
}

/// Client side of one handshake attempt with a single-use key pair.
pub struct ClientHandshake {
    token: SessionToken,
    auth_key: [u8; 32],
    client_nonce: [u8; NONCE_LEN],
    secret: EphemeralSecret,
    hello: [u8; HELLO_PACKET_LEN],
}

impl ClientHandshake {
    /// Generates a nonce and an ephemeral key pair and builds the hello packet.
    ///
    /// # Errors
    /// Returns [`ProtocolError::RandomUnavailable`] when the operating system
    /// random source fails or [`ProtocolError::KeyDerivation`] when keys cannot
    /// be derived.
    pub fn new(token: SessionToken) -> Result<Self, ProtocolError> {
        let auth_key = derive_auth_key(token.as_bytes())?;
        let client_nonce: [u8; NONCE_LEN] = random_bytes()?;
        let secret =
            EphemeralSecret::try_generate().map_err(|_| ProtocolError::RandomUnavailable)?;
        let mut hello = [0_u8; HELLO_PACKET_LEN];
        hello[..COMMON_HEADER_LEN].copy_from_slice(&common_header(PACKET_HELLO));
        hello[CLIENT_NONCE..HELLO_KEY].copy_from_slice(&client_nonce);
        hello[HELLO_KEY..HELLO_BODY_LEN].copy_from_slice(&encode_public_key(&secret)?);
        let mac = tag(&auth_key, &[HELLO_LABEL, &hello[..HELLO_BODY_LEN]])?;
        hello[HELLO_BODY_LEN..].copy_from_slice(&mac);
        Ok(Self {
            token,
            auth_key,
            client_nonce,
            secret,
            hello,
        })
    }

    /// Returns the hello packet; retransmissions must resend these exact bytes.
    pub const fn hello_packet(&self) -> &[u8; HELLO_PACKET_LEN] {
        &self.hello
    }

    /// Validates the accept packet and returns the client's secure channel.
    ///
    /// # Errors
    /// Returns [`ProtocolError::InvalidPacket`] for malformed packets or a
    /// different client nonce and [`ProtocolError::AuthenticationFailed`] when
    /// the tag does not verify.
    pub fn accept(&self, packet: &[u8]) -> Result<SecureChannel, ProtocolError> {
        if packet.len() != ACCEPT_PACKET_LEN {
            return Err(ProtocolError::InvalidPacket(
                "unexpected accept packet length",
            ));
        }
        if packet_type(packet)? != PACKET_ACCEPT {
            return Err(ProtocolError::InvalidPacket("unexpected packet type"));
        }
        if read_nonce(packet, CLIENT_NONCE)? != self.client_nonce {
            return Err(ProtocolError::InvalidPacket(
                "client nonce does not match hello",
            ));
        }
        let (body, mac) = packet.split_at(ACCEPT_BODY_LEN);
        let hello_body = &self.hello[..HELLO_BODY_LEN];
        verify_tag(&self.auth_key, &[ACCEPT_LABEL, hello_body, body], mac)?;
        let server_key = parse_public_key(&body[ACCEPT_KEY..])?;
        let shared = self.secret.diffie_hellman(&server_key);
        let keys = derive_session_keys(
            shared.raw_secret_bytes(),
            self.token.as_bytes(),
            hello_body,
            body,
        )?;
        SecureChannel::client(&keys)
    }
}

/// Server side of the handshake for one session token.
pub struct ServerHandshake {
    token: SessionToken,
    auth_key: [u8; 32],
}

impl ServerHandshake {
    /// Prepares a server handshake for `token`.
    ///
    /// # Errors
    /// Returns [`ProtocolError::KeyDerivation`] when the key cannot be derived.
    pub fn new(token: SessionToken) -> Result<Self, ProtocolError> {
        let auth_key = derive_auth_key(token.as_bytes())?;
        Ok(Self { token, auth_key })
    }

    /// Authenticates a hello packet and returns its client nonce.
    ///
    /// This is cheap (one HMAC) and performs no key agreement.
    ///
    /// # Errors
    /// Returns [`ProtocolError::InvalidPacket`] for malformed packets and
    /// [`ProtocolError::AuthenticationFailed`] when the tag does not verify.
    pub fn verify_hello(&self, packet: &[u8]) -> Result<[u8; NONCE_LEN], ProtocolError> {
        if packet.len() != HELLO_PACKET_LEN {
            return Err(ProtocolError::InvalidPacket(
                "unexpected hello packet length",
            ));
        }
        if packet_type(packet)? != PACKET_HELLO {
            return Err(ProtocolError::InvalidPacket("unexpected packet type"));
        }
        let (body, mac) = packet.split_at(HELLO_BODY_LEN);
        verify_tag(&self.auth_key, &[HELLO_LABEL, body], mac)?;
        read_nonce(packet, CLIENT_NONCE)
    }

    /// Authenticates a hello packet, performs the key agreement and builds the
    /// accept response together with the server's secure channel.
    ///
    /// # Errors
    /// Returns the errors of [`Self::verify_hello`], plus
    /// [`ProtocolError::RandomUnavailable`] and [`ProtocolError::KeyDerivation`].
    pub fn accept_hello(&self, packet: &[u8]) -> Result<ServerAcceptance, ProtocolError> {
        let client_nonce = self.verify_hello(packet)?;
        let hello_body = &packet[..HELLO_BODY_LEN];
        let client_key = parse_public_key(&hello_body[HELLO_KEY..])?;

        let server_nonce: [u8; NONCE_LEN] = random_bytes()?;
        let secret =
            EphemeralSecret::try_generate().map_err(|_| ProtocolError::RandomUnavailable)?;
        let mut accept = [0_u8; ACCEPT_PACKET_LEN];
        accept[..COMMON_HEADER_LEN].copy_from_slice(&common_header(PACKET_ACCEPT));
        accept[CLIENT_NONCE..SERVER_NONCE].copy_from_slice(&client_nonce);
        accept[SERVER_NONCE..ACCEPT_KEY].copy_from_slice(&server_nonce);
        accept[ACCEPT_KEY..ACCEPT_BODY_LEN].copy_from_slice(&encode_public_key(&secret)?);
        let mac = tag(
            &self.auth_key,
            &[ACCEPT_LABEL, hello_body, &accept[..ACCEPT_BODY_LEN]],
        )?;
        accept[ACCEPT_BODY_LEN..].copy_from_slice(&mac);

        let shared = secret.diffie_hellman(&client_key);
        let keys = derive_session_keys(
            shared.raw_secret_bytes(),
            self.token.as_bytes(),
            hello_body,
            &accept[..ACCEPT_BODY_LEN],
        )?;
        Ok(ServerAcceptance {
            accept_packet: accept,
            channel: SecureChannel::server(&keys)?,
            client_nonce,
            session_id: SessionId(session_id_bytes(&client_nonce, &server_nonce)),
        })
    }
}

/// Valid handshake result for the server.
pub struct ServerAcceptance {
    /// Response to send to the client; retransmissions resend the same bytes.
    pub accept_packet: [u8; ACCEPT_PACKET_LEN],
    /// Server side of the negotiated secure channel.
    pub channel: SecureChannel,
    /// Client nonce that identifies this handshake attempt.
    pub client_nonce: [u8; NONCE_LEN],
    /// Diagnostic session identifier.
    pub session_id: SessionId,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CODEC_PCM16, PACKET_AUDIO, PACKET_SERVER};

    fn token(byte: u8) -> SessionToken {
        SessionToken::from_bytes([byte; 32])
    }

    #[test]
    fn handshake_establishes_matching_keys_in_both_directions() {
        let client = ClientHandshake::new(token(1)).unwrap();
        let server = ServerHandshake::new(token(1)).unwrap();
        let mut accepted = server.accept_hello(client.hello_packet()).unwrap();
        let mut channel = client.accept(&accepted.accept_packet).unwrap();

        let up = channel.seal(PACKET_AUDIO, CODEC_PCM16, 1, b"up").unwrap();
        assert_eq!(accepted.channel.open(&up).unwrap().payload, b"up");
        let down = accepted.channel.seal(PACKET_SERVER, 1, 1, b"down").unwrap();
        assert_eq!(channel.open(&down).unwrap().payload, b"down");
        // A packet cannot be reflected back to its own sender.
        assert_eq!(
            channel.open(&up).err(),
            Some(ProtocolError::AuthenticationFailed)
        );
    }

    #[test]
    fn same_token_and_hello_never_reuse_keys() {
        let client = ClientHandshake::new(token(1)).unwrap();
        let server = ServerHandshake::new(token(1)).unwrap();
        let mut first = server.accept_hello(client.hello_packet()).unwrap();
        let second = server.accept_hello(client.hello_packet()).unwrap();
        assert_ne!(first.session_id, second.session_id);
        assert_eq!(first.session_id.to_string().len(), 16);
        let channel = client.accept(&second.accept_packet).unwrap();
        let packet = channel.seal(PACKET_AUDIO, CODEC_PCM16, 1, b"x").unwrap();
        assert_eq!(
            first.channel.open(&packet).err(),
            Some(ProtocolError::AuthenticationFailed)
        );
    }

    #[test]
    fn rejects_wrong_token_and_every_tampered_byte() {
        let client = ClientHandshake::new(token(1)).unwrap();
        let hello = *client.hello_packet();
        assert_eq!(
            ServerHandshake::new(token(2))
                .unwrap()
                .verify_hello(&hello)
                .err(),
            Some(ProtocolError::AuthenticationFailed)
        );
        let server = ServerHandshake::new(token(1)).unwrap();
        for index in 0..hello.len() {
            let mut tampered = hello;
            tampered[index] ^= 1;
            assert!(server.verify_hello(&tampered).is_err(), "byte {index}");
        }
        let accept = server.accept_hello(&hello).unwrap().accept_packet;
        for index in 0..accept.len() {
            let mut tampered = accept;
            tampered[index] ^= 1;
            assert!(client.accept(&tampered).is_err(), "byte {index}");
        }
        assert!(server.verify_hello(&hello[..hello.len() - 1]).is_err());
        assert!(client.accept(&accept[..accept.len() - 1]).is_err());
    }

    #[test]
    fn rejects_accept_for_another_client() {
        let first = ClientHandshake::new(token(1)).unwrap();
        let second = ClientHandshake::new(token(1)).unwrap();
        let server = ServerHandshake::new(token(1)).unwrap();
        let accepted = server.accept_hello(second.hello_packet()).unwrap();
        assert!(matches!(
            first.accept(&accepted.accept_packet),
            Err(ProtocolError::InvalidPacket(_))
        ));
    }
}
