//! Key derivation and HMAC helpers shared by the handshake and data channel.

use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::error::ProtocolError;
use crate::{MAC_LEN, NONCE_LEN, TOKEN_LEN};

type HmacSha256 = Hmac<Sha256>;

const AUTH_SALT: &[u8] = b"avy-mic/v2/auth-salt";
const AUTH_INFO: &[u8] = b"avy-mic/v2/auth-key";
const SESSION_SALT: &[u8] = b"avy-mic/v2/session-salt";
const CLIENT_TO_SERVER_INFO: &[u8] = b"avy-mic/v2/client-to-server";
const SERVER_TO_CLIENT_INFO: &[u8] = b"avy-mic/v2/server-to-client";
const SESSION_ID_LABEL: &[u8] = b"avy-mic/v2/session-id";
pub(crate) const HELLO_LABEL: &[u8] = b"avy-mic/v2/hello";
pub(crate) const ACCEPT_LABEL: &[u8] = b"avy-mic/v2/accept";

/// Directional AES-256-GCM keys of one session.
pub(crate) struct SessionKeys {
    pub(crate) client_to_server: [u8; 32],
    pub(crate) server_to_client: [u8; 32],
}

/// Generates `N` random bytes from the operating system.
pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N], ProtocolError> {
    let mut bytes = [0_u8; N];
    getrandom::getrandom(&mut bytes).map_err(|_| ProtocolError::RandomUnavailable)?;
    Ok(bytes)
}

fn expand(hkdf: &Hkdf<Sha256>, info: &[&[u8]]) -> Result<[u8; 32], ProtocolError> {
    let mut output = [0_u8; 32];
    hkdf.expand_multi_info(info, &mut output)
        .map_err(|_| ProtocolError::KeyDerivation)?;
    Ok(output)
}

/// Derives the handshake authentication key from the token.
pub(crate) fn derive_auth_key(token: &[u8; TOKEN_LEN]) -> Result<[u8; 32], ProtocolError> {
    expand(&Hkdf::new(Some(AUTH_SALT), token), &[AUTH_INFO])
}

/// Derives both direction keys from the ECDH secret, the token and the
/// handshake transcript.
///
/// Mixing the token keeps an attacker who only breaks the key agreement out;
/// mixing the ephemeral secret provides forward secrecy when the token leaks.
pub(crate) fn derive_session_keys(
    shared_secret: &[u8],
    token: &[u8; TOKEN_LEN],
    hello_body: &[u8],
    accept_body: &[u8],
) -> Result<SessionKeys, ProtocolError> {
    let mut ikm = [0_u8; 32 + TOKEN_LEN];
    if shared_secret.len() != 32 {
        return Err(ProtocolError::KeyDerivation);
    }
    ikm[..32].copy_from_slice(shared_secret);
    ikm[32..].copy_from_slice(token);
    let transcript = Sha256::new()
        .chain_update(hello_body)
        .chain_update(accept_body)
        .finalize();
    let hkdf = Hkdf::new(Some(SESSION_SALT), &ikm);
    Ok(SessionKeys {
        client_to_server: expand(&hkdf, &[CLIENT_TO_SERVER_INFO, &transcript])?,
        server_to_client: expand(&hkdf, &[SERVER_TO_CLIENT_INFO, &transcript])?,
    })
}

/// Derives the public diagnostic identifier of a nonce pair.
pub(crate) fn session_id_bytes(
    client_nonce: &[u8; NONCE_LEN],
    server_nonce: &[u8; NONCE_LEN],
) -> [u8; 8] {
    let digest = Sha256::new()
        .chain_update(SESSION_ID_LABEL)
        .chain_update(client_nonce)
        .chain_update(server_nonce)
        .finalize();
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&digest[..8]);
    bytes
}

fn mac(key: &[u8; 32], parts: &[&[u8]]) -> Result<HmacSha256, ProtocolError> {
    let mut mac =
        <HmacSha256 as Mac>::new_from_slice(key).map_err(|_| ProtocolError::KeyDerivation)?;
    for part in parts {
        mac.update(part);
    }
    Ok(mac)
}

/// Computes an HMAC tag over the concatenated parts.
pub(crate) fn tag(key: &[u8; 32], parts: &[&[u8]]) -> Result<[u8; MAC_LEN], ProtocolError> {
    Ok(mac(key, parts)?.finalize().into_bytes().into())
}

/// Verifies an HMAC tag over the concatenated parts in constant time.
pub(crate) fn verify_tag(
    key: &[u8; 32],
    parts: &[&[u8]],
    expected: &[u8],
) -> Result<(), ProtocolError> {
    mac(key, parts)?
        .verify_slice(expected)
        .map_err(|_| ProtocolError::AuthenticationFailed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// Vector computed independently and shared with the Android tests.
    #[test]
    fn key_schedule_matches_the_cross_platform_vector() {
        let token: [u8; TOKEN_LEN] = std::array::from_fn(|index| index as u8);
        assert_eq!(
            hex(&derive_auth_key(&token).unwrap()),
            "26fdd715293b27d8cbe9a7282bb26dc8557d0fd935de97925b9667d37965f874"
        );
        let keys = derive_session_keys(&[7; 32], &token, b"hello-body", b"accept-body").unwrap();
        assert_eq!(
            hex(&keys.client_to_server),
            "85b455bf344c146425064555ed28bd0827ec06882238207b7231e3e693e59a7b"
        );
        assert_eq!(
            hex(&keys.server_to_client),
            "e460eb1262c531472bfbd382ed5fcef2b10085d317afbbdeca0c7758be6f9f91"
        );
    }
}
