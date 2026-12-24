# ADR 0001: Workspace foundation and crate namespace

- Status: Accepted
- Date: 2026-12-24

## Context

The software name is `avy-mic` and the repository started empty. The project
needs a minimal Rust workspace that establishes shared contracts before audio,
transport, voice or UI work begins. The initial target layout used a different
crate prefix (`avyron-*`), which was rejected in favor of the software name.

## Decision

- Use `avy-mic-*` as the crate namespace, matching the software name `avy-mic`.
- Start with two crates, each holding real contracts:
  - `avy-mic-audio`: validated audio format types (`SampleRate`, `ChannelCount`,
    `SampleFormat`, `AudioFormat`) shared across future crates.
  - `avy-mic-core`: configuration (`AppConfig` and sections), typed errors and
    logging initialization.
- Defer all other crates until a concrete responsibility requires them; no
  placeholder crates.
- Use Rust edition 2024, resolver 3 and MSRV 1.85 (the minimum required by the
  edition and the `toml` dependency).
- Dependency policy for Phase 1: `serde`, `thiserror`, `toml`, `tracing` and
  `tracing-subscriber` with only the `fmt` feature; `serde_json` is a
  dev-dependency for serialization tests. No async runtime, audio backend,
  codec or networking dependencies yet.
- Configuration is TOML, rejects unknown fields and validates semantic
  constraints at load and save boundaries.
- Deny `unsafe_code` across the workspace; FFI crates added later must opt in
  locally with documentation.

## Consequences

- New crates are created only together with their first real responsibility.
- FFI wrappers (for example RNNoise or WebRTC processing) will need an explicit,
  isolated lint allowance in the dedicated binding crate or module.
- Defaults (48 kHz, 480 frames per block) are starting hypotheses to be
  validated by measurement in Phase 2, not performance guarantees.
