# avy-mic

avy-mic is a cross-platform, low-latency wireless microphone and real-time
voice platform: an Android phone streams microphone audio to a Linux or Windows
desktop, where the engine applies voice processing, mixing, soundboard playback
and routing to a virtual microphone or local outputs.

## Status

Phase 1 (core foundation): the Rust workspace, shared audio format contracts,
configuration model, logging setup, tests and CI definition exist. There is no
audio capture, streaming, UI or platform integration yet. See
[docs/ROADMAP.md](docs/ROADMAP.md).

## Repository layout

```text
crates/
  avy-mic-audio/  Shared validated audio format contracts
  avy-mic-core/   Configuration, typed errors and logging setup
docs/             Project context, roadmap and ADRs
.github/          CI workflow
```

## Requirements

- Rust 1.85 or newer (edition 2024, resolver 3). CI runs on stable Rust.

## Development

```sh
cargo check --workspace --all-targets --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
```

## Documentation

- [AGENTS.md](AGENTS.md): engineering rules and constraints
- [docs/PROJECT_CONTEXT.md](docs/PROJECT_CONTEXT.md): current state and next task
- [docs/ROADMAP.md](docs/ROADMAP.md): milestones, blockers and acceptance criteria
- [docs/decisions/](docs/decisions/): architecture decision records

## License

Not selected yet.
