//! Session token with redacted debug output.

use std::fmt;

use crate::TOKEN_LEN;
use crate::error::ProtocolError;

/// 256-bit pre-shared secret used to authenticate a streaming session.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionToken([u8; TOKEN_LEN]);

impl SessionToken {
    /// Generates a random token from the operating system random source.
    ///
    /// # Errors
    /// Returns [`ProtocolError::RandomUnavailable`] when the random source fails.
    pub fn generate() -> Result<Self, ProtocolError> {
        let mut bytes = [0_u8; TOKEN_LEN];
        getrandom::getrandom(&mut bytes).map_err(|_| ProtocolError::RandomUnavailable)?;
        Ok(Self(bytes))
    }

    /// Wraps an existing 32-byte token.
    pub fn from_bytes(bytes: [u8; TOKEN_LEN]) -> Self {
        Self(bytes)
    }

    /// Returns the raw token bytes.
    pub fn as_bytes(&self) -> &[u8; TOKEN_LEN] {
        &self.0
    }

    /// Parses a token from hexadecimal text, ignoring leading and trailing
    /// whitespace.
    ///
    /// # Errors
    /// Returns [`ProtocolError::InvalidToken`] when the text is not exactly 64
    /// hexadecimal characters.
    pub fn from_hex(text: &str) -> Result<Self, ProtocolError> {
        let trimmed = text.trim();
        if trimmed.len() != TOKEN_LEN * 2 {
            return Err(ProtocolError::InvalidToken);
        }
        let decoded = hex::decode(trimmed).map_err(|_| ProtocolError::InvalidToken)?;
        let bytes: [u8; TOKEN_LEN] = decoded
            .try_into()
            .map_err(|_| ProtocolError::InvalidToken)?;
        Ok(Self(bytes))
    }

    /// Formats the token as lowercase hexadecimal text.
    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }
}

impl fmt::Debug for SessionToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SessionToken([redacted])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip_and_redacted_debug() {
        let token = SessionToken::from_bytes([0xab; TOKEN_LEN]);
        let hex = token.to_hex();
        assert_eq!(hex.len(), 64);
        assert_eq!(SessionToken::from_hex(&format!(" {hex}\n")).unwrap(), token);
        assert!(!format!("{token:?}").contains(&hex));
    }

    #[test]
    fn rejects_malformed_hex() {
        assert_eq!(
            SessionToken::from_hex("00"),
            Err(ProtocolError::InvalidToken)
        );
        assert_eq!(
            SessionToken::from_hex(&"zz".repeat(TOKEN_LEN)),
            Err(ProtocolError::InvalidToken)
        );
    }
}
