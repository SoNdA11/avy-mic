# Phase 11 transport resilience validation

Date: 2026-12-26

This slice covers the first transport-resilience increment of Phase 11:
receive-side reordering, an adaptive jitter buffer, simple packet loss
concealment and playback-ring backpressure. Handshake rate limiting, replay
protection and session identifiers are covered separately in
`docs/development/phase11-handshake-hardening.md`. Opus, FEC, forward
secrecy/rekey and native `pipewire-rs` streaming remain pending.

## Environment

- Host: Linux 7.3.10-arch1-1 x86_64, GNOME on Wayland, PipeWire 1.6.12 with
  `pipewire-pulse`.
- Rust: stable 1.90.0 (`rustfmt`, `clippy`), MSRV check toolchain 1.88.0,
  cargo-audit 0.23.0.
- Audio output used for real-audio tests:
  `pipewire:alsa_output.platform-snd_aloop.0.analog-stereo`.
- Frontend: Node v22.24.0, npm 10.9.9, React 19.3.1, Vite 8.4.6, TypeScript
  5.9.3.

## Implemented scope

- `crates/avy-mic-stream/src/jitter.rs`: `JitterBuffer` rewritten as a bounded
  sequence-ordered reorder buffer for decrypted protocol blocks, with
  `PlayoutBlock`, `JitterStats`, an RFC 3550-style arrival jitter EWMA
  (`alpha = 1/16`), adaptive target depth
  `clamp(min + round(2 * jitter / 10 ms), min, max)`, capacity
  `max(32, 2 * max_target)`, late/duplicate/overflow accounting, up to three
  attenuated repeated-block concealment blocks, skip-ahead after longer gaps,
  one underrun episode per drained interval, and `reset` that clears playout
  state while keeping cumulative counters (ADR 0008).
- `crates/avy-mic-stream`: re-exports `PlayoutBlock` and `JitterStats`; removed
  the unused `crossbeam-queue` dependency from the stream crate.
- `crates/avy-mic-host/src/session.rs`: `ReceiveSession` owns the adaptive
  buffer (`prefill_blocks..=ring_blocks - 1`), resets it on a new authenticated
  handshake, feeds session-relative arrival timestamps, pushes blocks only when
  every active playback ring has room within the current target depth,
  observes playback-ring underruns, and exposes `SessionSnapshot.jitter`.
- `crates/avy-mic-stream/src/receiver.rs`: `ReceiverStats.lost_packets` now
  tracks a 64-entry received-sequence mask relative to the highest sequence.
  Late reordered blocks clear gaps inferred when a higher sequence arrived
  first, so reordering no longer inflates the receiver loss count; duplicates
  remain replay-dropped.
- Diagnostics: CLI `receive` stats line adds
  `jb[buf=... target=... arrival_jitter=...ms reordered=... dropped=... plc=...
  skipped=... underruns=...]`; desktop backend `SnapshotDto.jitter`
  (`JitterStatsDto`, camelCase) and the React Diagnostics panel show target,
  buffered, arrival jitter, reordered, dropped, concealed, skipped and underrun
  counters.
- Documentation: ADR 0008, ADR 0003/0004 follow-up notes,
  `docs/PROJECT_CONTEXT.md`, `docs/ROADMAP.md` and README updated.
- Wire protocol v1, packet sizes, codec byte and the Android client are
  unchanged.

## Automated checks

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Passed (exit 0) |
| `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` | Passed (exit 0) |
| `cargo test --workspace --all-features --locked` | 82 passed, 0 failed, 2 ignored |
| `cargo +1.88.0 check --workspace --all-targets --locked` | Passed (exit 0) |
| `cargo audit` | Exit 0, 524 crate dependencies scanned against 1691 advisories, no vulnerabilities, 9 allowed warnings |
| `cd apps/desktop && npm run typecheck` | Passed (exit 0) |
| `cd apps/desktop && npm test` | 5 passed, 0 failed (`node --test src/format.test.ts`) |
| `cd apps/desktop && npm run build` | Passed: `dist/index.html` 0.39 kB, CSS 5.63 kB (gzip 1.87 kB), JS 232.21 kB (gzip 72.14 kB) |

Rust test breakdown: `avy-mic-audio` 6, `avy-mic-core` 11, `avy-mic-audio-io`
18, `avy-mic-host` 6, `avy-mic-desktop` 5 passed + 2 ignored, `avy-mic-mixer`
3, `avy-mic-protocol` 14, `avy-mic-soundboard` 4, `avy-mic-stream` 8 unit +
5 loopback integration tests, `avy-mic-voice` 2. The eight new `avy-mic-stream`
unit tests cover sequence reordering, single-block concealment, three-block
attenuation cap and skip-ahead, underrun resync, playback-underrun episode
counting, adaptive target growth/decay with bounds, late/duplicate/overflow
drops, and reset preserving counters. The loopback test
`reordered_and_lost_udp_blocks_recover_in_playout_and_loss_counters` performs a
real UDP handshake and sends authenticated blocks in order `1, 3, 2, 5, 6`,
then verifies that `StreamReceiver` reports one truly missing packet (sequence
4) after sequence 2 clears its inferred gap, drops a resent duplicate without
changing the loss count, and that `JitterBuffer` emits `1, 2, 3, concealed 3,
5, 6` with one reordered block and one concealed block.

## CLI loopback run

```sh
cargo build -p avy-mic-cli --locked
./target/debug/avy-mic token --out /tmp/opencode/avy-mic-phase11.token
./target/debug/avy-mic receive \
  --listen 127.0.0.1:47811 \
  --token-file /tmp/opencode/avy-mic-phase11.token \
  --output pipewire:alsa_output.platform-snd_aloop.0.analog-stereo \
  --duration-ms 3500 --stats-interval-ms 1000 &
sleep 0.5
./target/debug/avy-mic send-test \
  --peer 127.0.0.1:47811 \
  --token-file /tmp/opencode/avy-mic-phase11.token \
  --duration-ms 2000 --stats-interval-ms 0
```

Observed: sender exit 0 (`blocks=200 frames=96000 last_seq=200`), receiver exit
0. At t=3.00 s the receiver reported `accepted=1`, `audio_pkts=200
frames=96000`, `auth_fail=0 replay=0 invalid=0 unauthorized=0 lost=0`,
`jb[buf=0 target=2 arrival_jitter=0.10ms reordered=0 dropped=0 plc=0 skipped=0
underruns=1]`, `pushed=96000 dropped=0`, local output `peak=-12.00dBFS
rms=-16.77dBFS`, and `stream_errors=0`. The single underrun episode was
recorded after the sender stopped and the playback ring drained to silence; it
was not repeated during the final second.

## Desktop real-audio E2E

```sh
AVY_MIC_E2E_OUTPUT=pipewire:alsa_output.platform-snd_aloop.0.analog-stereo \
  cargo test -p avy-mic-desktop --locked -- --ignored --nocapture
```

Observed: both ignored tests passed (2 passed, 0 failed, 0.84 s).
`session_runs_through_manager_with_real_audio` asserts snapshot jitter
`dropped_blocks == 0`, `concealed_blocks == 0` and `target_blocks >= 4` (prefill
4) alongside the existing receiver, loopback playback, meter and soundboard
checks. `session_recovers_reordered_and_missing_udp_blocks` sends a real UDP
handshake followed by authenticated sequences
`1, 2, 3, 4, 6, 5, 7, 8, 9, 10, 11, 13..20` (sequence 5 reordered after 6,
sequence 12 omitted) and verifies through `SessionManager` that the session
reports `audio_packets == 19`, `handshakes_accepted == 1`, `auth_failures == 0`,
`replay_dropped == 0`, `lost_packets == 1`, `reordered_blocks == 1`,
`dropped_blocks == 0`, `concealed_blocks == 1`, `skipped_blocks == 0` and a
non-silent local meter.

## Limitations

- Reordering and loss were injected deterministically over loopback UDP (raw
  handshake and sealed out-of-order/omitted sequences), not over a real LAN;
  real Wi-Fi/LAN behavior remains unvalidated.
- No FEC, retransmission or Opus-grade concealment. Concealment repeats the
  last real block with 0.5x attenuation for at most three blocks and then skips
  ahead.
- Adaptive target depth is bounded by the configured playback ring
  (`ring_blocks - 1`); a small ring limits jitter absorption latency.
- Physical Android device capture and real Wi-Fi/LAN jitter remain
  unvalidated.
