# ADR 0005: Streaming threat model and authentication

- Status: Accepted
- Date: 2026-12-24

## Context

avy-mic must never expose an unauthenticated remote microphone endpoint by
default. The Phase 3 proof of concept sends microphone audio from an Android
phone over UDP to a desktop receiver. The network path is untrusted, while the
two endpoints are assumed to be under the user's control. This ADR records the
assets, trust boundaries, mitigations and residual risks for protocol v1.

## Assets and trust boundaries

- **Assets:** microphone audio confidentiality and integrity; the 256-bit
  session token; derived session keys; integrity/availability of the desktop
  playback stream; token files and app process memory.
- **Trusted endpoints:** the Android app process and the desktop receiver
  process. Both are assumed uncompromised and run under the user's account.
- **Untrusted network:** any network between the phone and desktop, including
  shared Wi-Fi, LANs and VPN transport unless the user adds their own layer.
- **Out of scope:** compromised phone or desktop, rooted/administrator malware,
  acoustic side channels, electron/physical attacks, traffic-analysis
  resistance, volumetric DDoS, and discovery/NAT traversal.

## Adversary capabilities

- A passive observer can read, record and delay every UDP datagram.
- An active attacker can inject, modify, duplicate, reorder, drop or spoof
  source addresses of datagrams.
- An attacker without the token can attempt online handshake guessing, replay
  captured handshakes, send malformed/oversized packets and flood the receiver.
- A local unprivileged user on the desktop might try to read the token file;
  on Unix the CLI creates it with mode `0600` and refuses to overwrite an
  existing file.
- A user who shares or reuses a token is outside the technical controls; token
  generation is random (32 bytes from the operating system RNG) and tokens are
  shown/entered once.

## Decision

- **Session token:** 256-bit pre-shared secret shared out of band (for example
  by displaying it from `avy-mic token` and typing it into the Android app).
  The token is never sent over the network. `SessionToken` debug formatting is
  redacted; the CLI never logs the token; the Android app keeps the token and
  derived keys in memory only and masks the input field.
- **Handshake:** client sends `HELLO` containing a fresh 16-byte client nonce and
  a 32-byte HMAC-SHA256 tag over a domain-separated label and the client nonce,
  keyed by an authentication key derived from the token with HKDF-SHA256.
  Server verifies the tag in constant time, generates a fresh 16-byte server
  nonce, replies with `ACCEPT` (echoed client nonce, server nonce, HMAC-SHA256
  tag over the accept label and both nonces). The client verifies the echoed
  client nonce and accept tag before sending audio.
- **Key derivation:** HKDF-SHA256 with distinct ASCII salt and info labels for
  the authentication key, session root and direction key, binding both nonces
  into the session root. Only the client-to-server media key is defined in
  protocol v1. Detailed labels and wire offsets are in `docs/protocol-v1.md`.
- **Audio protection:** AES-256-GCM with a 12-byte nonce composed of four zero
  bytes followed by the big-endian 64-bit sequence number. The entire 18-byte
  audio header is authenticated as AAD. Sequence numbers start at 1 and are
  never reused within a session key; a fresh handshake produces fresh nonces and
  a fresh key. GCM ciphertext and 16-byte tag must verify before samples are
  delivered.
- **Replay protection:** a 64-entry sliding window updated only after successful
  AEAD verification. Duplicate, stale and out-of-window sequence numbers are
  rejected and counted. Packets are bounded to 994 bytes; malformed headers,
  wrong types/codec/version, non-zero reserved fields or wrong lengths are
  discarded before decryption.
- **Session binding and exposure:** the receiver keeps one active peer address
  and drops audio from any other address. The CLI binds `127.0.0.1:47800` by
  default; accepting remote peers requires an explicit `--listen 0.0.0.0:47800`
  (or a specific LAN address). No default remote microphone endpoint exists.
- **Android packet path:** uses the platform `HmacSHA256` and
  `AES/GCM/NoPadding` providers with the same HKDF construction and wire layout
  as the Rust protocol crate; interoperability is exercised by the emulator
  handshake/stream test against the Rust receiver.

## Residual risks and limitations

- **Pre-shared key compromise:** anyone who learns the token can authenticate,
  stream and decrypt future sessions. Use a fresh token per session and
  distribute it over a trusted channel.
- **No forward secrecy or post-compromise security:** key agreement is
  token-derived HKDF without Diffie-Hellman; compromise of the long-term token
  compromises recorded and future sessions because session keys derive from the
  token and the handshake nonces are public on the wire. A future version should
  add ephemeral key exchange if that property is required.
- **Handshake denial of service:** an unauthenticated or replayed valid `HELLO`
  costs HMAC work and can replace the active session, causing a denial of
  service even though the attacker cannot produce valid audio. There is no rate
  limiting, cookie challenge or session epoch yet. The 70-byte accept reply to
  a 54-byte hello gives a small reflection/amplification factor only after tag
  validation; spoofed-source hello traffic should be filtered or rate limited.
- **Network metadata:** an observer still sees source/destination addresses,
  packet timing, fixed packet sizes and sequence progression; header fields
  are authenticated but not encrypted because the receiver needs them to select
  keys and sequence numbers.
- **Transport reliability:** UDP loss, duplication and reordering are detected
  or bounded by the replay window, but there is no retransmission, congestion
  control, FEC or concealment. An active attacker can drop or delay packets
  freely.
- **Local process security:** the Android app stores the token and keys in
  normal process memory for the streaming session and does not implement
  background capture, secure input or on-disk encryption. Desktop token files
  are protected by Unix file permissions; other platforms must enforce
  equivalent permissions.
- **Physical/device validation:** Android emulator testing used a near-silent
  virtual microphone; physical microphone capture, acoustic leakage and
  hardware latency remain unvalidated.
