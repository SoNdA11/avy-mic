//! Key derivation and HMAC helpers shared by the handshake and audio layers.

use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::error::ProtocolError;
use crate::{CLIENT_NONCE_LEN, MAC_LEN, SERVER_NONCE_LEN, TOKEN_LEN};

type HmacSha256 = Hmac<Sha256>;

const AUTH_SALT: &[u8] = b"avy-mic/v1/auth-salt";
const AUTH_INFO: &[u8] = b"avy-mic/v1/auth-key";
const SESSION_SALT: &[u8] = b"avy-mic/v1/session-salt";
const SESSION_INFO_PREFIX: &[u8] = b"avy-mic/v1/session-root";
const DIRECTION_SALT: &[u8] = b"avy-mic/v1/direction-salt";
const CLIENT_TO_SERVER_INFO: &[u8] = b"avy-mic/v1/client-to-server";
const HELLO_LABEL: &[u8] = b"avy-mic/v1/hello";
const ACCEPT_LABEL: &[u8] = b"avy-mic/v1/accept";

/// Generates `N` random bytes from the operating system.
pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N], ProtocolError> {
    let mut bytes = [0_u8; N];
    getrandom::getrandom(&mut bytes).map_err(|_| ProtocolError::RandomUnavailable)?;
    Ok(bytes)
}

fn hkdf_32(salt: &[u8], ikm: &[u8], info: &[u8]) -> Result<[u8; 32], ProtocolError> {
    let mut output = [0_u8; 32];
    Hkdf::<Sha256>::new(Some(salt), ikm)
        .expand(info, &mut output)
        .map_err(|_| ProtocolError::KeyDerivation)?;
    Ok(output)
}

/// Derives the token authentication key.
pub(crate) fn derive_auth_key(token: &[u8; TOKEN_LEN]) -> Result<[u8; 32], ProtocolError> {
    hkdf_32(AUTH_SALT, token, AUTH_INFO)
}

/// Derives the client-to-server media key for a handshake nonce pair.
pub(crate) fn derive_client_to_server_key(
    token: &[u8; TOKEN_LEN],
    client_nonce: &[u8; CLIENT_NONCE_LEN],
    server_nonce: &[u8; SERVER_NONCE_LEN],
) -> Result<[u8; 32], ProtocolError> {
    let mut session_info = [0_u8; SESSION_INFO_PREFIX.len() + CLIENT_NONCE_LEN + SERVER_NONCE_LEN];
    let mut offset = 0;
    session_info[offset..offset + SESSION_INFO_PREFIX.len()].copy_from_slice(SESSION_INFO_PREFIX);
    offset += SESSION_INFO_PREFIX.len();
    session_info[offset..offset + CLIENT_NONCE_LEN].copy_from_slice(client_nonce);
    offset += CLIENT_NONCE_LEN;
    session_info[offset..offset + SERVER_NONCE_LEN].copy_from_slice(server_nonce);

    let root = hkdf_32(SESSION_SALT, token, &session_info)?;
    hkdf_32(DIRECTION_SALT, &root, CLIENT_TO_SERVER_INFO)
}

/// Computes the HMAC tag of a hello message.
pub(crate) fn hello_tag(
    auth_key: &[u8; 32],
    client_nonce: &[u8; CLIENT_NONCE_LEN],
) -> Result<[u8; MAC_LEN], ProtocolError> {
    let mut mac = HmacSha256::new_from_slice(auth_key).map_err(|_| ProtocolError::KeyDerivation)?;
    mac.update(HELLO_LABEL);
    mac.update(client_nonce);
    let mut output = [0_u8; MAC_LEN];
    output.copy_from_slice(&mac.finalize().into_bytes());
    Ok(output)
}

/// Verifies the HMAC tag of a hello message in constant time.
pub(crate) fn verify_hello_tag(
    auth_key: &[u8; 32],
    client_nonce: &[u8; CLIENT_NONCE_LEN],
    tag: &[u8],
) -> Result<(), ProtocolError> {
    let mut mac = HmacSha256::new_from_slice(auth_key).map_err(|_| ProtocolError::KeyDerivation)?;
    mac.update(HELLO_LABEL);
    mac.update(client_nonce);
    mac.verify_slice(tag)
        .map_err(|_| ProtocolError::AuthenticationFailed)
}

/// Computes the HMAC tag of an accept message.
pub(crate) fn accept_tag(
    auth_key: &[u8; 32],
    client_nonce: &[u8; CLIENT_NONCE_LEN],
    server_nonce: &[u8; SERVER_NONCE_LEN],
) -> Result<[u8; MAC_LEN], ProtocolError> {
    let mut mac = HmacSha256::new_from_slice(auth_key).map_err(|_| ProtocolError::KeyDerivation)?;
    mac.update(ACCEPT_LABEL);
    mac.update(client_nonce);
    mac.update(server_nonce);
    let mut output = [0_u8; MAC_LEN];
    output.copy_from_slice(&mac.finalize().into_bytes());
    Ok(output)
}

/// Verifies the HMAC tag of an accept message in constant time.
pub(crate) fn verify_accept_tag(
    auth_key: &[u8; 32],
    client_nonce: &[u8; CLIENT_NONCE_LEN],
    server_nonce: &[u8; SERVER_NONCE_LEN],
    tag: &[u8],
) -> Result<(), ProtocolError> {
    let mut mac = HmacSha256::new_from_slice(auth_key).map_err(|_| ProtocolError::KeyDerivation)?;
    mac.update(ACCEPT_LABEL);
    mac.update(client_nonce);
    mac.update(server_nonce);
    mac.verify_slice(tag)
        .map_err(|_| ProtocolError::AuthenticationFailed)
}
