# avy-mic

Use an Android phone as a wireless microphone for a Linux computer. The phone
streams encrypted audio over the local network; the computer cleans up the
voice, mixes in soundboard pads and exposes the result as a virtual microphone
for calls, games and recorders.

- Opus with forward error correction (or uncompressed PCM) in 10 ms packets
- Adaptive buffering that follows the network and compensates clock drift
- Noise suppression, automatic loudness and voice profiles
- Soundboard, also controlled from the phone
- Pairing by QR code; mutual authentication, AES-256-GCM and forward secrecy

Linux and Android are supported. The [Windows port](docs/windows.md) has not
started.

## Usage

1. Start the desktop application and press **Start listening**.
2. Press **Show code**. In the Android app tap **Scan pairing code**, then
   **Start**.
3. Select **avy-mic** as the microphone in your application.

Phone and computer must reach each other over the network. If the phone reports
that the desktop is unreachable, allow incoming UDP port 47800 in the firewall,
for example with nftables:

```sh
sudo nft add rule inet filter input ip saddr 192.168.1.0/24 udp dport 47800 accept
```

The pairing code contains the session token. It changes whenever the desktop
application is restarted and is never stored.

### Command line

```sh
avy-mic receive --listen 0.0.0.0:47800 --virtual-mic   # prints a pairing code
avy-mic receive --help                                 # voice, buffering, sounds
avy-mic process --input in.wav --output out.wav        # voice chain on a file
avy-mic devices
avy-mic monitor                                        # local input to output
avy-mic token --out session.token
avy-mic send-test --peer 127.0.0.1:47800 --token-file session.token
```

`receive` listens on loopback unless `--listen` says otherwise.

## Building

Requirements:

- Rust 1.88+, CMake, a C compiler, `pkg-config`, `clang`
- Debian/Ubuntu packages: `libclang-dev libasound2-dev libpipewire-0.3-dev
  libspa-0.2-dev libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev libxdo-dev
  librsvg2-dev`
- Node.js 22+ for the desktop interface
- JDK 21, Android SDK platform 36, build-tools 36.1.0, NDK 27.0.12077973 and
  CMake 3.22.1 for the Android app
- At runtime: PipeWire with `pipewire-pulse`, and `pactl`

`scripts/install-linux.sh` builds the desktop application and adds it to the
application menu of the current user. Individual steps:

```sh
cargo build --release -p avy-mic-cli

cd apps/desktop && npm ci && npx tauri build --bundles deb,rpm

cd apps/android && ./gradlew assembleDebug
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

## Development

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo audit
cd apps/desktop && npm run typecheck && npm test && npm run build
cd apps/android && ./gradlew testDebugUnitTest connectedDebugAndroidTest
```

The desktop crate embeds the built interface, so run `npm run build` once before
building the workspace.

```text
apps/cli                 command line application
apps/desktop             Tauri 2 application (React, Rust backend in src-tauri)
apps/android             Kotlin/Compose application, libopus through JNI
crates/avy-mic-audio     formats and resampling
crates/avy-mic-audio-io  devices, capture and playback (CPAL)
crates/avy-mic-codec     Opus and PCM
crates/avy-mic-core      configuration and logging
crates/avy-mic-host      receive session, routing, virtual microphone, pairing
crates/avy-mic-mixer     channel mixing and meters
crates/avy-mic-protocol  packet formats and cryptography
crates/avy-mic-soundboard  sound decoding and pads
crates/avy-mic-stream    UDP sessions and jitter buffer
crates/avy-mic-voice     voice processing
```

## Documentation

- [Project context](docs/PROJECT_CONTEXT.md) and [roadmap](docs/ROADMAP.md)
- [Windows port plan](docs/windows.md)
- [Protocol v2](docs/protocol-v2.md)
- [Architecture decisions](docs/decisions/)
- [Validation records](docs/development/)
- [Engineering rules](AGENTS.md)

## License

Not selected yet.
