# Phase 11 handshake hardening validation

Date: 2026-12-26

This slice hardens `StreamReceiver` against `HELLO` floods and replayed valid
handshakes, and adds receiver-local session identity/epoch diagnostics. It
complements `docs/development/phase11-transport-resilience.md`; no protocol v1
wire field, packet size, key derivation step or Android client code changed.

## Implemented scope

- `crates/avy-mic-protocol/src/handshake.rs`, `src/crypto.rs`:
  - `ServerHandshake::verify_hello` validates the hello header and HMAC and
    returns the client nonce without creating a session.
  - `SessionId` is a diagnostic 16-hex-character identifier derived as the first
    8 bytes of `SHA-256("avy-mic/v1/session-id" || client_nonce ||
    server_nonce)`. It is not transmitted and not used in key derivation;
    `ServerAcceptance::session_id` exposes it.
- `crates/avy-mic-stream/src/handshake_guard.rs`:
  - `HandshakeLimits` and `StreamReceiver::bind_with_limits` configure per
    source IP token buckets (default burst 8, 4/s) and global token buckets
    (default burst 64, 16/s), with at most 32 tracked source IPs (least
    recently seen eviction). All checks run before HMAC verification; zero
    limits return `StreamError::InvalidConfig`.
  - Bounded `VecDeque` cache of the last 64 accepted handshakes (client nonce,
    source address, accept packet). A retransmitted `HELLO` from the same
    address resends the exact cached `ACCEPT` without replacing the session
    (`handshake_retransmits`); a cached nonce from another address is rejected
    (`handshake_replays`). Defaults cover the clients' 200 ms `HELLO` retry
    loop within the 3 s handshake timeout.
- `crates/avy-mic-stream/src/receiver.rs`:
  - New `ReceiverStats` fields `handshake_rate_limited`, `handshake_replays`,
    `handshake_retransmits`, `session_epoch` (0 before any session, incremented
    per newly accepted handshake) and `session_id`.
  - `StreamReceiver::active_session_id`; all protected state is bounded and no
    per-packet heap allocation occurs in the guard.
  - Fresh-nonce reconnects/Android 5 s refreshes still replace the active
    session; same-address retransmissions keep the original key and session.
- `crates/avy-mic-host/src/session.rs`: `ReceiveSession::step` resets the
  jitter buffer on `session_epoch` change instead of counting accepted
  handshakes.
- Diagnostics: CLI `receive` stats line adds
  `rate_limited`, `replays`, `retransmits`, `epoch` and `sid`; desktop
  `ReceiverStatsDto` adds camelCase fields (`sessionId` as 16-hex string or
  `null`), and the React Diagnostics panel shows session and handshake
  retransmit/replay/rate-limit counters.
- Documentation: ADR 0005 update, protocol v1 receiver rules/statistics, ADR
  0003 follow-up note, ROADMAP, PROJECT_CONTEXT and README.

## Automated checks

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Passed (exit 0) |
| `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` | Passed (exit 0) |
| `cargo test --workspace --all-features --locked` | 93 passed, 0 failed, 2 ignored |
| `cargo +1.88.0 check --workspace --all-targets --locked` | Passed (exit 0) |
| `cargo audit` | Exit 0, 524 crate dependencies scanned against 1691 advisories, no vulnerabilities, 9 allowed warnings |
| `cd apps/desktop && npm run typecheck` | Passed (exit 0) |
| `cd apps/desktop && npm test` | 5 passed, 0 failed |
| `cd apps/desktop && npm run build` | Passed |
| `AVY_MIC_E2E_OUTPUT=<loopback sink> cargo test -p avy-mic-desktop --locked -- --ignored --nocapture` | 2 passed, 0 failed (0.84 s) |

New Rust tests:

- 5 unit tests in `avy-mic-stream::handshake_guard`: token bucket burst/refill,
  global cap across source addresses, LRU peer-table bound, cache
  retransmit/replay/eviction behavior, and zero-limit validation.
- 4 loopback integration tests:
  - `repeated_hello_retransmits_cached_accept_without_new_session` sends the
    same valid `HELLO` twice from one UDP socket, verifies byte-identical
    `ACCEPT`, `handshakes_accepted == 1`, `handshake_retransmits == 1`,
    `session_epoch == 1`, and that audio sealed with the first accept still
    decrypts.
  - `replayed_hello_from_another_peer_does_not_replace_session` sends the
    captured `HELLO` from a second UDP socket; the replay gets no reply,
    `handshake_replays == 1`, `session_epoch == 1`, the original peer/session
    id remain active and original audio still decrypts.
  - `handshake_rate_limit_drops_excess_hellos_and_rejects_invalid_limits`
    sends 5 distinct valid hellos with burst 2 and 1/s refill, expecting
    `handshakes_accepted == 2`, `handshake_rate_limited == 3`,
    `handshake_failures == 0`, `session_epoch == 2`, plus an invalid zero-limit
    bind rejection.
  - `new_handshake_rotates_session_epoch_and_binds_new_peer` connects a second
    legitimate socket with a fresh nonce, verifies epoch 2 and a new session
    id, accepts its audio, and rejects old-session audio as
    `unauthorized_peer_packets == 1`.
- 2 protocol tests: `verify_hello` returns the expected nonce and rejects
  tampered/short packets; session ids are 16 hex characters and differ when the
  server nonce differs.
- Desktop ignored E2E tests now assert `session_epoch == 1`, a 16-character
  `session_id` and zero rate-limit/replay/retransmission counters while
  exercising real audio and the perturbed UDP stream.

## CLI loopback run

```sh
cargo build -p avy-mic-cli --locked
./target/debug/avy-mic token --out /tmp/opencode/avy-mic-phase11-hardening.token
./target/debug/avy-mic receive \
  --listen 127.0.0.1:47812 \
  --token-file /tmp/opencode/avy-mic-phase11-hardening.token \
  --output pipewire:alsa_output.platform-snd_aloop.0.analog-stereo \
  --duration-ms 3500 --stats-interval-ms 1000 &
sleep 0.5
./target/debug/avy-mic send-test \
  --peer 127.0.0.1:47812 \
  --token-file /tmp/opencode/avy-mic-phase11-hardening.token \
  --duration-ms 2000 --stats-interval-ms 0
```

Observed: sender exit 0 (`blocks=200 frames=96000 last_seq=200`), receiver exit
0. Final receiver line contained
`rx[datagrams=201 hello=1 accepted=1 handshake_fail=0 rate_limited=0 replays=0
retransmits=0 audio_pkts=200 frames=96000 auth_fail=0 replay=0 invalid=0
unauthorized=0 lost=0 seq=200 epoch=1 sid=<16 hex> ctrl_pkts=0
ctrl_actions=0]`, `pushed=96000 dropped=0`, `stream_errors=0`, `peak=-12.00
dBFS`, and one underrun episode after the sender stopped.

## Interoperability and limitations

- Wire compatibility: all packet formats, sizes, HMAC/HKDF inputs and key
  schedule remain protocol v1. The Android client source is unchanged and its
  fresh-nonce handshake/refresh remains accepted; same-address retries of one
  `HELLO` now receive the cached `ACCEPT` instead of replacing the session.
  Android Gradle/JVM/emulator tests were not re-run for this slice because no
  Android or wire code changed.
- Residual risks are recorded in ADR 0005: no handshake cookie challenge;
  spoofed-source floods can exhaust the global bucket and delay handshakes;
  source-IP buckets are shared by clients behind one NAT; replay protection only
  covers the last 64 accepted handshakes, so an older captured valid `HELLO` or
  one replayed from a spoofed active-peer address can still reset the session.
- Session ids are diagnostic only and must not be used as authentication or
  key material.
- Validation used deterministic loopback UDP and the local PipeWire loopback
  sink; real LAN/Wi-Fi, Android device and the 5 s Android refresh under `HELLO`
  loss were not exercised physically.
