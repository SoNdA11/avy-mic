# Project Context

## Architecture

```text
phone: AudioRecord → Opus+FEC → AES-256-GCM → UDP
desktop session thread: UDP → jitter buffer → decoder → voice chain → mixer
                        (+ soundboard) → resampler → lock-free queue
audio callback: queue → virtual microphone and/or speakers
```

Cargo workspace, edition 2024, MSRV 1.88:

- `avy-mic-audio`: format types, windowed-sinc `Resampler`.
- `avy-mic-audio-io`: CPAL devices, capture, playback, lock-free counters.
- `avy-mic-codec`: Opus and PCM16 encoder/decoder with loss concealment.
- `avy-mic-core`: TOML configuration, logging.
- `avy-mic-protocol`: protocol v2 packets and cryptography, no I/O.
- `avy-mic-stream`: `StreamReceiver`, `StreamSender`, `JitterBuffer`, handshake
  rate limits.
- `avy-mic-voice`: `VoiceProcessor` (RNNoise, gain, dynamics, limiter).
- `avy-mic-mixer`, `avy-mic-soundboard`: mixing, pads, sound file decoding.
- `avy-mic-host`: `ReceiveSession` shared by CLI and desktop, virtual
  microphone, live settings, pairing links.
- `apps/cli`, `apps/desktop` (Tauri 2, React 19), `apps/android` (Kotlin,
  Compose, libopus through JNI).

## Decisions

| ADR | Decision |
| --- | --- |
| 0001 | Workspace, naming, 48 kHz mono f32 engine, 480-frame blocks |
| 0002 | CPAL with PipeWire first, ALSA as fallback |
| 0003 | UDP with blocking sockets, one active client |
| 0005 | 256-bit token shared out of band, never sent, logged or stored |
| 0006 | Virtual microphone from PipeWire-Pulse modules through `pactl` |
| 0007 | Tauri desktop; the backend owns settings, sounds and token |
| 0008 | Adaptive jitter buffer, clock drift compensation |
| 0009 | Protocol v2: ephemeral P-256 ECDH, return channel, key renewal |
| 0010 | Opus 48 kbit/s with in-band FEC; PCM16 optional |
| 0011 | One voice chain based on RNNoise |

## Status

All phases except 9 (Windows virtual microphone driver) are implemented and
validated on Linux x86_64 and a physical Android 16 phone. Evidence:
`docs/development/phase12-physical-device.md`.

## Known limitations

- **Windows:** no virtual microphone. The desktop was never built there. Blocked
  by the lack of a Windows environment, driver kit and signing certificate.
- **CI** is defined but has never run; it requires a push.
- **Distribution:** desktop packages are unsigned and were built but not
  installed on Debian or Fedora. The APK is a debug build; a store or release
  build needs a signing key.
- Latency figures are the software buffers of the desktop. Capture, encoding,
  network transit and the virtual microphone add to them and were not measured.
- Output devices must support 48 kHz; PipeWire converts for all others.
- Restarting the desktop application creates a new token, so phones must scan
  the code again.
- Discovery, NAT traversal and multiple simultaneous phones are not supported.
- `cargo audit` lists unmaintained and unsound transitive dependencies of Tauri
  for which no patched version is reachable.

## Commands

See `README.md`. Tests that need hardware:

```sh
AVY_MIC_E2E_OUTPUT=<output id> cargo test -p avy-mic-desktop -- --ignored
cd apps/android && ./gradlew connectedDebugAndroidTest
```

Gradle needs JDK 21 (`JAVA_HOME`) and `ANDROID_HOME`.

## Next task

Port the desktop side to Windows: `docs/windows.md`. Independently, make the CI
jobs pass after the first push.
