# Project Context

## Architecture

Cargo workspace (resolver 3, edition 2024, MSRV 1.85):

- `crates/avy-mic-audio`: validated audio format contracts (`SampleRate`,
  `ChannelCount`, `SampleFormat`, `AudioFormat`, `AudioFormatError`).
- `crates/avy-mic-core`: `config` (`AppConfig`, `AudioConfig`, `LoggingConfig`,
  `LogLevel`, TOML parse/serialize and validation), `error` (`ConfigError`),
  `logging` (`init_logging`, `LoggingError`).

No other crates exist yet. There is no audio I/O, transport, codec, voice
processing, mixer, UI, Android or Windows code.

## Confirmed decisions

- Software name `avy-mic`; crate namespace `avy-mic-*` (ADR 0001).
- Defaults: 48 kHz sample rate, 480 frames per block (10 ms); valid range for
  frames per block is 16..=8192. TOML configuration rejects unknown fields.
- Dependencies: `serde`, `thiserror`, `toml`, `tracing`, `tracing-subscriber`
  (`fmt` feature only); `serde_json` is dev-only.
- `unsafe_code` denied workspace-wide; `missing_docs` enabled in library crates.
- Planned engine baseline: float32 DSP. Linux is the first implementation
  platform; PipeWire is the Linux target. No audio backend selected yet.

## Implementation status

- Phase 0 (repository assessment) and Phase 1 (core foundation) complete.
- Verified on Linux x86_64: stable Rust 1.90.0 (`fmt`, `clippy -D warnings`,
  `test`, `check`, `cargo audit`) and Rust 1.85.0 (`cargo check --locked`).
- 17 tests: 6 in `avy-mic-audio`, 11 in `avy-mic-core`.

## Known limitations

- CI workflow is defined but has not run on GitHub yet.
- No audio hardware validation, fixtures, benchmarks or latency measurements;
  current defaults are unvalidated hypotheses.
- Windows and Android are untested; only Linux x86_64 was built.

## Important commands

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo audit
```

## Immediate next task

Phase 2: local audio proof of concept on Linux — enumerate devices, capture
microphone audio, process fixed-size blocks with no allocations in the callback,
play locally and measure latency/buffer behavior. Evaluate CPAL as the I/O
abstraction and record the backend decision in an ADR.
