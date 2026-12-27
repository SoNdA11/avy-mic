# ADR 0009: Protocol v2 with forward secrecy and a return channel

- Status: Accepted
- Date: 2026-12-27
- Supersedes the packet formats of ADR 0003 and the handshake of ADR 0005

## Context

Protocol v1 had four defects that could not be fixed compatibly:

1. Session keys depended only on the token and public nonces. A leaked token
   decrypted every recorded session.
2. CONTROL packets were unauthenticated and unacknowledged.
3. The client received nothing after the handshake. It could not notice a dead
   receiver and therefore repeated the handshake every 5 s, which reset the
   jitter buffer each time.
4. The phone had no way to know which soundboard pads exist.

No released client exists, so compatibility with v1 has no value.

## Decision

- Ephemeral ECDH is mixed with the token. An attacker needs the token to
  authenticate and an ephemeral private key to decrypt.
- **P-256** instead of X25519: the platform provider supports it on every
  Android version from API 26, while X25519 requires a newer one. No additional
  cryptographic library is needed in the app. Rust uses the `p256` crate.
- Separate keys per direction, separate nonce and replay spaces per packet type.
- The receiver reports status, control acknowledgements and pads on an encrypted
  return channel. Its silence is the client's liveness signal.
- Control packets are repeated until acknowledged; the replay window prevents
  repeated execution.
- Keys are renewed in-band every 10 minutes without interrupting the audio.

The format is specified in `docs/protocol-v2.md`.

## Consequences

- A token leaked after a session no longer exposes that session. Someone who has
  the token *during* pairing can still impersonate either side; the token
  remains the only authentication.
- The receiver performs an elliptic curve operation per authenticated HELLO.
  Verifying the HMAC first and limiting accepted handshakes bounds that cost.
- Rust and Kotlin implement the protocol independently. A shared key schedule
  vector and tests with the physical phone guard the compatibility.
- Residual: no cookie challenge. A flood of spoofed HELLO packets cannot reach
  the elliptic curve code without the token but can consume the per-address
  budget of a phone. Packet sizes and timing remain visible to observers.
