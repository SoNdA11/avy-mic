# avy-mic

avy-mic is a cross-platform, low-latency wireless microphone and real-time
voice platform: an Android phone streams microphone audio to a Linux or Windows
desktop, where the engine applies voice processing, mixing, soundboard playback
and routing to a virtual microphone or local outputs.

## Status

Phase 3 (network streaming proof of concept): authenticated protocol v1 streams
fixed 10 ms mono 48 kHz PCM16 blocks over UDP with a 256-bit pre-shared token,
HMAC-SHA256 handshake, HKDF-SHA256 key derivation, AES-256-GCM audio and a
replay window. The CLI can generate tokens, receive/play streams and send a test
tone; an Android Jetpack Compose app captures microphone audio with
`AudioRecord` and streams it to the desktop. A physical Android device and real
network jitter are not yet validated (emulator input was near-silence). See
[docs/ROADMAP.md](docs/ROADMAP.md),
[docs/development/phase3-streaming.md](docs/development/phase3-streaming.md) and
[ADR 0005](docs/decisions/0005-threat-model.md).

## Repository layout

```text
apps/
  cli/              `avy-mic` diagnostics, monitor and stream commands
  android/          Kotlin + Jetpack Compose Android capture app
crates/
  avy-mic-audio/    Shared validated audio format contracts
  avy-mic-audio-io/ CPAL device enumeration, monitor and playback sessions
  avy-mic-core/     Configuration, typed errors and logging setup
  avy-mic-protocol/ Protocol v1 framing, crypto, PCM16 and replay window
  avy-mic-stream/   Blocking UDP receiver/sender sessions
docs/               Project context, roadmap, ADRs, protocol spec and validation
.github/            CI workflow (Rust checks, audit and Android debug build)
```

## Requirements

- Rust 1.85 or newer (edition 2024, resolver 3). CI runs on stable Rust.
- Linux build dependencies: `pkg-config`, `clang`, `libclang-dev`,
  `libasound2-dev`, `libpipewire-0.3-dev`, `libspa-0.2-dev` (Debian/Ubuntu
  names). PipeWire is the primary Linux host; ALSA is the fallback.
- Android build: JDK 21, Android SDK platform 36 and build-tools 36.1.0
  (`ANDROID_HOME` or `ANDROID_SDK_ROOT`), plus the Gradle wrapper 8.14.3.
- Windows is not validated yet; Android has been built and emulator-tested only.

## Usage

### Local audio

```sh
cargo run --release -p avy-mic-cli -- devices
cargo run --release -p avy-mic-cli -- devices --host alsa
cargo run --release -p avy-mic-cli -- monitor \
  --host pipewire \
  --input pipewire:alsa_input.platform-snd_aloop.0.analog-stereo \
  --output pipewire:alsa_output.platform-snd_aloop.0.analog-stereo \
  --gain-db -6 \
  --duration-ms 2000 \
  --stats-interval-ms 500
```

Without `--duration-ms`, `monitor` runs until interrupted. `--help` lists all
options.

### Authenticated streaming

Generate a 64-character hex session token once and write it to a new file with
mode 0600 (do not commit or share the token file):

```sh
cargo run --release -p avy-mic-cli -- token --out /tmp/avy.token
```

Start a receiver on loopback (default listen address is `127.0.0.1:47800`) and
play to an explicit output device:

```sh
cargo run --release -p avy-mic-cli -- receive \
  --listen 127.0.0.1:47800 \
  --token-file /tmp/avy.token \
  --host pipewire \
  --output pipewire:alsa_output.platform-snd_aloop.0.analog-stereo \
  --duration-ms 3000
```

Send a 1 kHz test tone from another terminal:

```sh
cargo run --release -p avy-mic-cli -- send-test \
  --peer 127.0.0.1:47800 \
  --token-file /tmp/avy.token \
  --tone-hz 1000 --level-dbfs -12 --duration-ms 2000
```

To accept a phone or emulator, bind a reachable interface explicitly, for
example `--listen 0.0.0.0:47800` (or a specific LAN address). The receiver
requires UDP port 47800 (or the chosen port) and rejects peers without the
token. There is no default unauthenticated remote endpoint.

### Android app

Build the debug APK:

```sh
cd apps/android
JAVA_HOME=/path/to/jdk21 ANDROID_HOME=/path/to/Android/Sdk ./gradlew :app:assembleDebug
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

In the app, enter the desktop host address (for the Android emulator, `10.0.2.2`
maps to the host loopback), the UDP port, and the matching session token, grant
the microphone permission and press Start. Capture runs in the foreground while
the activity is visible; the token and derived keys stay in memory only and the
field is masked. For a physical device use the desktop's LAN IP and start the
receiver with `--listen 0.0.0.0:47800` (or the LAN address).

## Development

```sh
cargo check --workspace --all-targets --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo +1.85.0 check --workspace --all-targets --locked
cargo audit
```

## Documentation

- [AGENTS.md](AGENTS.md): engineering rules and constraints
- [docs/PROJECT_CONTEXT.md](docs/PROJECT_CONTEXT.md): current state and next task
- [docs/ROADMAP.md](docs/ROADMAP.md): milestones, blockers and acceptance criteria
- [docs/protocol-v1.md](docs/protocol-v1.md): wire format and key schedule
- [docs/decisions/](docs/decisions/): architecture decision records (0003–0005
  cover transport, codec and threat model)
- [docs/development/phase2-local-audio.md](docs/development/phase2-local-audio.md):
  Phase 2 hardware validation
- [docs/development/phase3-streaming.md](docs/development/phase3-streaming.md):
  Phase 3 loopback and Android emulator validation

## License

Not selected yet.
