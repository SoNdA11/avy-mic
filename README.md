# avy-mic

avy-mic is a cross-platform, low-latency wireless microphone and real-time
voice platform: an Android phone streams microphone audio to a Linux or Windows
desktop, where the engine applies voice processing, mixing, soundboard playback
and routing to a virtual microphone or local outputs.

## Status

Phase 2 (local audio proof of concept on Linux): audio hosts and devices can be
enumerated, a microphone or capture sink can be monitored to a local output
through fixed 480-frame float32 blocks with a lock-free queue and gain/clipping,
and diagnostics report levels, callback timing, buffer occupancy, underruns and
dropped frames. Streaming, voice processing, UI, Android and Windows code do
not exist yet. See [docs/ROADMAP.md](docs/ROADMAP.md) and
[docs/development/phase2-local-audio.md](docs/development/phase2-local-audio.md).

## Repository layout

```text
apps/
  cli/              `avy-mic` command-line diagnostics and local monitor
crates/
  avy-mic-audio/    Shared validated audio format contracts
  avy-mic-audio-io/ CPAL-based device enumeration and local monitor pipeline
  avy-mic-core/     Configuration, typed errors and logging setup
docs/               Project context, roadmap, ADRs and validation notes
.github/            CI workflow
```

## Requirements

- Rust 1.85 or newer (edition 2024, resolver 3). CI runs on stable Rust.
- Linux build dependencies: `pkg-config`, `clang`, `libclang-dev`,
  `libasound2-dev`, `libpipewire-0.3-dev`, `libspa-0.2-dev` (Debian/Ubuntu
  names). PipeWire is the primary Linux host; ALSA is the fallback.
- Windows and Android are not validated yet.

## Usage

```sh
cargo run --release -p avy-mic-cli -- devices
cargo run --release -p avy-mic-cli -- devices --host alsa
```

Monitor an input device to an output device (use explicit device identifiers to
avoid playing unexpected audio on the default output):

```sh
cargo run --release -p avy-mic-cli -- monitor \
  --host pipewire \
  --input pipewire:alsa_input.platform-snd_aloop.0.analog-stereo \
  --output pipewire:alsa_output.platform-snd_aloop.0.analog-stereo \
  --gain-db -6 \
  --duration-ms 2000 \
  --stats-interval-ms 500
```

Without `--duration-ms`, `monitor` runs until interrupted. `--help` lists all
options (`--sample-rate`, `--frames-per-block`, `--ring-blocks`,
`--prefill-blocks`, `--gain-db`). PipeWire sink devices used as `--input`
capture that sink's monitor.

## Development

```sh
cargo check --workspace --all-targets --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo audit
```

## Documentation

- [AGENTS.md](AGENTS.md): engineering rules and constraints
- [docs/PROJECT_CONTEXT.md](docs/PROJECT_CONTEXT.md): current state and next task
- [docs/ROADMAP.md](docs/ROADMAP.md): milestones, blockers and acceptance criteria
- [docs/decisions/](docs/decisions/): architecture decision records
- [docs/development/phase2-local-audio.md](docs/development/phase2-local-audio.md):
  hardware, measurements and limitations from the Phase 2 validation

## License

Not selected yet.
