# ADR 0003: Streaming transport

- Status: Accepted; packet formats superseded by ADR 0009
- Date: 2026-12-24

## Context

Phase 3 needs to move fixed 10 ms microphone blocks from an Android client to a
Linux desktop receiver with low latency. The transport must not block real-time
audio callbacks, must keep the dependency set small, must work with MSRV 1.85
and `unsafe_code = "deny"`, and must support an authenticated session so that no
unauthenticated remote microphone endpoint exists by default.

The first proof of concept targets a LAN or an existing VPN link (for example
Tailscale or WireGuard) where the user can enter the desktop address. NAT
traversal, discovery and internet-scale congestion control are out of scope for
now.

## Options considered

1. **TCP.** Reliable, ordered delivery avoids implementing loss detection, but
   head-of-line blocking and retransmission add unbounded latency to real-time
   audio. Audio blocks that arrive late are useless and holding newer blocks
   behind them only increases delay.
2. **QUIC or WebRTC (`quinn`, `webrtc-rs`, libwebrtc).** Provides encryption,
   loss recovery, congestion control, ICE and jitter buffering, but brings a
   large dependency tree, an async runtime or native WebRTC build, and a
   certificate/identity model that is disproportionate for a LAN proof of
   concept. Several implementations are difficult to keep within MSRV 1.85,
   the no-`unsafe` rule and the Android APK size budget.
3. **UDP with a purpose-built protocol crate.** Use `std::net::UdpSocket` in a
   blocking network loop with timeouts and put all framing, authentication, key
   derivation, AEAD and replay protection in a pure-Rust protocol crate. No
   async runtime is required because network threads are separate from audio
   callbacks; each side has one active stream.

Option 3 was selected.

## Decision

- Protocol v1 uses UDP datagrams with a maximum packet size of 994 bytes: a
  54-byte `HELLO`, a 70-byte `ACCEPT` and 994-byte `AUDIO` blocks. The audio
  datagram fits within the IPv6 minimum MTU payload (1232 bytes) and typical
  Ethernet/IPv4 MTU payload (1472 bytes), so no IP fragmentation is expected on
  normal links.
- The wire format, key schedule and validation rules are specified in
  `docs/protocol-v1.md`.
- `crates/avy-mic-protocol` owns packet framing, token handling, HMAC-SHA256
  handshake authentication, HKDF-SHA256 key derivation, AES-256-GCM audio
  sealing/opening, PCM16 conversion and the 64-entry replay window. It performs
  no I/O and has no `unsafe` code.
- `crates/avy-mic-stream` owns UDP sessions built on blocking
  `std::net::UdpSocket`. `StreamSender::connect` sends `HELLO` with a retry
  interval and a total timeout, validates the `ACCEPT` response, then sends
  numbered audio blocks. `StreamReceiver::poll` reads one datagram with a read
  timeout, handles the handshake, binds the session to one peer address and
  returns authenticated blocks. It never runs in an audio callback; the CLI
  moves received blocks into the bounded playback ring buffer.
- One receiver accepts one active peer at a time. A valid `HELLO` (from a peer
  that knows the token) establishes a fresh session and replaces any previous
  session. Audio datagrams from other addresses are counted as unauthorized and
  dropped.
- Loss is detected by sequence gaps (`lost_packets`); there is no retransmission
  or forward error correction, so a missing block simply produces a gap in
  playback. The replay window accepts out-of-order blocks within 64 sequence
  numbers of the highest authenticated sequence and rejects duplicates and older
  blocks.
- The receiver binds loopback (`127.0.0.1:47800`) by default in the CLI.
  Accepting a remote peer requires an explicit `--listen` address such as
  `0.0.0.0:47800`. The Android client sends to a user-entered host and port
  (`10.0.2.2` from the emulator for the host loopback address).
- No `tokio` or other async runtime is added. Network code uses blocking sockets
  with timeouts on dedicated non-real-time threads; the protocol crate is
  independent of the socket layer and can be reused by Windows or Android
  implementations.

## Consequences

- The transport is simple, fast and dependency-light, and the protocol crate is
  reusable from Rust, Kotlin/JCA or future C ABI bindings.
- Reliability, congestion control, NAT traversal and discovery are not
  provided yet. The proof of concept assumes a reasonable LAN or VPN path;
  Phase 11 adds an adaptive receive-side jitter buffer and simple packet loss
  concealment in ADR 0008. Retransmission and forward error correction remain
  future work.
- Security depends on the pre-shared 256-bit session token and the handshake
  defined in ADR 0005. There is no forward secrecy and no rekeying within a
  session; reconnecting performs a new handshake with fresh nonces.
- Because UDP has no connection state, a replayed valid `HELLO` can reset the
  active session and cause a denial of service even without revealing the token.
  Receiver-side handshake token buckets, accepted-nonce retransmission/replay
  handling and session identifiers/epoch are implemented (ADR 0005 update,
  2026-12-26); residual risks remain a cookie-challenge gap, cache-eviction
  window and spoofed-source bucket exhaustion.
- TCP, QUIC and WebRTC were not chosen, so desktop and mobile firewalls must
  allow the selected UDP port (default 47800).
