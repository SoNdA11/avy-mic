# Project Context

## Architecture

Cargo workspace (resolver 3, edition 2024, MSRV 1.85):

- `crates/avy-mic-audio`: validated audio format contracts (`SampleRate`,
  `ChannelCount`, `SampleFormat`, `AudioFormat`, `AudioFormatError`) and
  processing limits (`MIN_FRAMES_PER_BLOCK`, `MAX_FRAMES_PER_BLOCK`).
- `crates/avy-mic-audio-io`: CPAL 0.18 audio I/O (native PipeWire host primary,
  ALSA fallback). Modules: `device` (host/device enumeration),
  `monitor` (session setup, format selection, stream building, `DeviceSelection`,
  `MonitorConfig`, `MonitorInfo`, `MonitorSession`), `pipeline` (allocation-free
  capture block assembly, gain/clamp, channel conversion), `counters`
  (lock-free diagnostics and snapshots), `error` (`AudioIoError`).
- `crates/avy-mic-core`: `config` (`AppConfig`, `AudioConfig`, `LoggingConfig`,
  `LogLevel`, TOML parse/serialize and validation; re-exports frame limits),
  `error` (`ConfigError`), `logging` (`init_logging`, `LoggingError`, writes to
  stderr).
- `apps/cli` (package `avy-mic-cli`, binary `avy-mic`): clap 4 commands
  `devices` and `monitor` for local diagnostics.

No transport, codec, voice processing, mixer, soundboard, UI, Android or
Windows code exists yet.

## Confirmed decisions

- Software name `avy-mic`; crate namespace `avy-mic-*` (ADR 0001).
- Defaults: 48 kHz sample rate, 480 frames per block (10 ms); valid range for
  frames per block is 16..=8192. TOML configuration rejects unknown fields.
- Dependencies: `serde`, `thiserror`, `toml`, `tracing`,
  `tracing-subscriber` (`fmt` feature), `cpal` 0.18 with `pipewire` feature,
  `crossbeam-queue` 0.3, `clap` 4 derive; `serde_json` is dev-only.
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
- Diagnostics use relaxed atomics: callback counts/times, callback block size
  range, processed block count, captured/pushed/dropped/invalid/played/underrun/
  clipped frames, peak/RMS dBFS, buffered-frame/latency estimate, stream error
  count.

## Implementation status

- Phase 0 (repository assessment), Phase 1 (core foundation) and Phase 2 (local
  audio proof of concept) complete.
- Verified on Linux x86_64: stable Rust 1.90.0 (`fmt`, `clippy -D warnings`,
  `test`, `check`, `cargo audit`) and Rust 1.85.0 (`cargo check --locked`).
- 32 tests: 6 in `avy-mic-audio`, 1 unit + 10 integration in `avy-mic-core`,
  15 in `avy-mic-audio-io`.
- Hardware validation (2026-12-24, PipeWire 1.6.12, ALSA loopback, release
  build): PipeWire delivered 256-frame callbacks while the capture path produced
  fixed 480-frame blocks; injected `-12.04 dBFS` 1 kHz tone measured at
  `-12.04 dBFS` input with `0` dropped/underrun/clipped frames and output
  exactly 6 dB lower at `--gain-db -6`; `--gain-db 18` clamped output to
  `0.00 dBFS` and counted clipped frames; ALSA host worked with 480-frame
  callbacks and one startup block of underrun. Details in
  `docs/development/phase2-local-audio.md`.

## Known limitations

- No resampling; non-engine sample rates are rejected.
- PipeWire callback size is controlled by the graph (measured 256 frames even
  with `BufferSize::Fixed(480)`); fixed blocks are guaranteed by avy-mic's
  capture assembler, not the driver.
- Latency is a software-side buffered-frame estimate plus callback timing, not
  an acoustic or hardware round-trip measurement.
- ALSA loopback validation covered startup/diagnostics with silence only;
  signal pass-through was validated on PipeWire.
- Ctrl-C stops the CLI without printing the final summary; use `--duration-ms`
  for deterministic runs.
- PipeWire build on Linux requires PipeWire/Spa and ALSA headers, clang and
  pkg-config; CI installs them explicitly.
- CI workflow is defined but has not run on GitHub yet.
- Windows and Android are untested; only Linux x86_64 was built.

## Important commands

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo audit
cargo build --release -p avy-mic-cli
./target/release/avy-mic devices
./target/release/avy-mic monitor --help
```

## Immediate next task

Phase 3 (network streaming): evaluate transport, codec and threat model,
record ADRs, and define the Android capture-to-desktop streaming proof of
concept before implementation. Revisit resampling and Android/Windows audio
backends when those targets enter scope.
