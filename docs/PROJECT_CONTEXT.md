# Project Context

## Architecture

Cargo workspace (resolver 3, edition 2024, MSRV 1.85):

- `crates/avy-mic-audio`: validated audio format contracts (`SampleRate`,
  `ChannelCount`, `SampleFormat`, `AudioFormat`, `AudioFormatError`) and
  processing limits (`MIN_FRAMES_PER_BLOCK`, `MAX_FRAMES_PER_BLOCK`).
- `crates/avy-mic-protocol`: pure protocol v1 implementation with no I/O and no
  `unsafe`: session token, HMAC-SHA256 hello/accept handshake, HKDF-SHA256 key
  derivation, AES-256-GCM audio sealing/opening, 64-entry replay window,
  PCM16LE conversion and packet framing (`docs/protocol-v1.md`).
- `crates/avy-mic-stream`: blocking `std::net::UdpSocket` streaming sessions
  (`StreamReceiver`, `StreamSender`, typed `StreamError`, receiver counters) on
  top of the protocol crate. No async runtime; one active peer per receiver.
- `crates/avy-mic-audio-io`: CPAL 0.18 audio I/O (native PipeWire host primary,
  ALSA fallback). Modules: `device` (host/device enumeration), `monitor`
  (capture + local playback session), `playback` (`PlaybackConfig`,
  `PlaybackInfo`, `PlaybackProducer`, `PlaybackSession` for externally fed
  playback), `pipeline` (allocation-free capture block assembly, gain/clamp,
  channel conversion), `counters` (lock-free diagnostics and snapshots),
  `error` (`AudioIoError`).
- `crates/avy-mic-core`: `config` (`AppConfig`, `AudioConfig`, `LoggingConfig`,
  `LogLevel`, TOML parse/serialize and validation; re-exports frame limits),
  `error` (`ConfigError`), `logging` (`init_logging`, `LoggingError`, writes to
  stderr).
- `apps/cli` (package `avy-mic-cli`, binary `avy-mic`): clap 4 commands
  `devices`, `monitor`, `token`, `receive` and `send-test`.
- `apps/android`: Kotlin + Jetpack Compose debug app (compile SDK 36, min SDK
  26, target SDK 35) that captures 48 kHz mono PCM16 with `AudioRecord`,
  performs the protocol v1 handshake and AES-256-GCM sealing with JCA
  primitives, and sends UDP blocks to a desktop host. Token and keys are kept in
  memory only; capture runs in the foreground while the activity is visible.

## Confirmed decisions

- Software name `avy-mic`; crate namespace `avy-mic-*` (ADR 0001).
- Defaults: 48 kHz sample rate, 480 frames per block (10 ms); valid range for
  frames per block is 16..=8192. TOML configuration rejects unknown fields.
- Dependencies: `serde`, `thiserror`, `toml`, `tracing`,
  `tracing-subscriber` (`fmt` feature), `cpal` 0.18 with `pipewire` feature,
  `crossbeam-queue` 0.3, `clap` 4 derive; `serde_json` is dev-only.
  Protocol/stream additions: `aes-gcm` 0.10, `hmac` 0.12, `sha2` 0.10,
  `hkdf` 0.12, `getrandom` 0.2, `hex` 0.4; no `tokio`. Android uses Compose BOM
  2025.10.01, material3, activity-compose, lifecycle-runtime-ktx, core-ktx and
  coroutines-android; crypto uses JDK `HmacSHA256`/`AES/GCM/NoPadding`.
- `unsafe_code` denied workspace-wide; `missing_docs` enabled in library crates.
- Engine baseline: mono f32 at the engine sample rate, fixed processing blocks;
  Linux is the first implementation platform with PipeWire as primary host
  (ADR 0002). No resampling yet: devices must support the engine sample rate and
  fixed block size.
- Local monitor path: device callback -> downmix to mono -> fixed-size block
  assembly (preallocated block in capture callback) -> gain + clamp -> bounded
  lock-free `ArrayQueue<f32>` (`ring_blocks * frames_per_block`, prefilled with
  `prefill_blocks` silence blocks) -> playback callback duplicates mono across
  output channels. Callbacks perform no allocation, locking, I/O or logging.
- Network playback path: UDP polling (network thread) -> handshake/auth/
  decrypt/replay check -> `PlaybackProducer::push_block` -> bounded lock-free
  `ArrayQueue<f32>` -> playback callback. Diagnostics reuse the monitor
  counters; external pushes are counted via `record_network_push`.
- Transport decision (ADR 0003): UDP with std blocking sockets, max 994-byte
  datagrams, one active peer, no retransmission/FEC/jitter buffer yet.
- Codec decision (ADR 0004): PCM16LE mono 48 kHz, 480 frames (960 bytes) per
  10 ms datagram, 994 bytes with header and GCM tag (~795 kbps protocol
  payload); Opus deferred.
- Threat model (ADR 0005): 256-bit pre-shared token; HKDF-SHA256 auth/session/
  direction keys; HMAC-SHA256 hello/accept with fresh 16-byte nonces; AES-256-GCM
  audio with AAD header and nonce `00000000 || seq_be8`; replay window of 64
  updated after AEAD verification; token never sent on wire; token file created
  with mode 0600 and `create_new`; CLI `receive` binds `127.0.0.1:47800` by
  default. A remote bind requires an explicit `--listen`.
- Diagnostics use relaxed atomics: callback counts/times, callback block size
  range, processed block count, captured/pushed/dropped/invalid/played/underrun/
  clipped frames, peak/RMS dBFS, buffered-frame/latency estimate, stream error
  count.

## Implementation status

- Phase 0 (repository assessment), Phase 1 (core foundation), Phase 2 (local
  audio proof of concept) and Phase 3 (authenticated UDP streaming proof of
  concept) complete.
- Verified on Linux x86_64 (2026-12-24): Rust 1.90.0 (`fmt`, `clippy -D
  warnings`, `test`, release CLI build), Rust 1.85.0 (`cargo check --locked`)
  and `cargo audit` (cargo-audit 0.23.0 scanned 183 crate dependencies against
  1691 advisories, exit 0, no vulnerabilities reported).
- 50 tests: 6 in `avy-mic-audio`, 1 unit + 10 integration in `avy-mic-core`,
  18 in `avy-mic-audio-io`, 12 in `avy-mic-protocol`, 3 loopback integration
  tests in `avy-mic-stream`.
- Android build verified locally: `./gradlew :app:assembleDebug` produced a
  debug APK with Gradle 8.14.3, AGP 8.13.0, Kotlin 2.2.20, JDK 21 and Android
  SDK platform 36 / build-tools 36.1.0.
- CLI hardware loopback validation (2026-12-24, PipeWire 1.6.12, ALSA loopback,
  release build): `token --out` created a mode 0600 token file; `send-test`
  sent a 1 kHz -12 dBFS tone in 200 blocks and `receive` accepted the handshake,
  decrypted all 200 blocks (96000 frames, no auth/replay/invalid/lost/drops) and
  played it on the loopback sink with output peak `-12.00 dBFS`; see
  `docs/development/phase3-streaming.md`.
- Android emulator validation (2026-12-24, Android 16 / API 36 x86_64 emulator):
  wrong token produced 15 rejected hellos and no session, app reported handshake
  timeout; matching token streamed 570 authenticated blocks (273600 frames) over
  6 s with no auth/replay/invalid/lost/dropped frames and desktop playback
  consumed 272480 frames. Emulator virtual microphone was near-silence (peak
  `-84.29 dBFS`), so physical microphone content was not validated.
- Phase 2 hardware validation remains as recorded in
  `docs/development/phase2-local-audio.md` (PipeWire 256-frame callbacks with
  fixed 480-frame engine blocks, gain/clipping and ALSA fallback).

## Known limitations

- No resampling; non-engine sample rates are rejected.
- PipeWire callback size is controlled by the graph (measured 256 frames even
  with `BufferSize::Fixed(480)`); fixed blocks are guaranteed by avy-mic's
  capture assembler, not the driver.
- Latency is a software-side buffered-frame estimate plus callback timing, not
  an acoustic or hardware round-trip measurement.
- UDP transport has no retransmission, congestion control, FEC, jitter buffer or
  packet loss concealment. The 8-block (80 ms) playback ring dropped 640 frames
  in an earlier 9 s emulator run; a jitter/backpressure strategy is follow-up
  work.
- Protocol v1 is uncompressed PCM16 (~795 kbps); Opus/compression and
  server-to-client streaming are deferred.
- Security limitations (ADR 0005): pre-shared token only, no forward secrecy,
  no rekeying, no handshake rate limiting; a replayed valid `HELLO` can reset
  the active session (denial of service) without revealing the token. Token
  file permissions are enforced on Unix only; Android keeps the token in process
  memory and masks it in the UI.
- Android was validated only on an x86_64 emulator with near-silent virtual
  input. Physical device microphone capture, real acoustic fidelity,
  background/foreground-service capture, battery/Doze behavior and real Wi-Fi/
  LAN jitter are unverified. No Android unit or instrumentation tests exist yet.
- The Android CI job is defined but has not run on GitHub Actions yet, and CI
  overall has not run on GitHub. The Android build was verified locally only.
- Ctrl-C stops the CLI without printing the final summary; use `--duration-ms`
  for deterministic runs.
- PipeWire build on Linux requires PipeWire/Spa and ALSA headers, clang and
  pkg-config; CI installs them explicitly.
- Windows and macOS are unbuilt/untested; only Linux x86_64 was built and the
  Android APK was built and emulator-tested.

## Important commands

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo +1.85.0 check --workspace --all-targets --locked
cargo build --release -p avy-mic-cli
./target/release/avy-mic devices
./target/release/avy-mic monitor --help
./target/release/avy-mic token --out /tmp/avy.token
./target/release/avy-mic receive --listen 127.0.0.1:47800 --token-file /tmp/avy.token --output <device>
./target/release/avy-mic send-test --peer 127.0.0.1:47800 --token-file /tmp/avy.token
cd apps/android && ./gradlew :app:assembleDebug
```

## Immediate next task

Validate Phase 3 on a physical Android device and add a small jitter/ring
buffer policy, then plan Phase 4 (Voice Studio). Revisit resampling, Opus and
Android background capture when those targets enter scope.
