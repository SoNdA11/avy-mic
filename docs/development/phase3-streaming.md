# Phase 3 streaming validation

Date: 2026-12-24

## Environment

- Host: Linux 7.3.9-arch1-1 x86_64, 11th Gen Intel Core i5-1135G7, 8 logical
  CPUs. PipeWire 1.6.12 with WirePlumber 0.5.21 and PulseAudio 15 compatibility.
- Desktop audio device for streaming output: ALSA loopback sink
  `pipewire:alsa_output.platform-snd_aloop.0.analog-stereo` (2 ch, 48000 Hz,
  f32). Laptop speakers/headphones were not used.
- Rust: stable toolchain (rustc 1.90.0, cargo 1.90.0) for builds/tests and Rust
  1.85.0 for the MSRV check; release CLI build.
- Android: emulator 36.3.10.0, AVD `avymic` on
  `system-images/android-36.1/google_apis_playstore/x86_64` (Android 16 / API
  36), KVM acceleration, `-allow-host-audio`, headless window. Android Studio
  was not used; Gradle wrapper 8.14.3 was run with JetBrains Runtime 21.0.11,
  AGP 8.13.0, Kotlin 2.2.20, Compose BOM 2025.10.01, compile SDK 36, min SDK 26,
  target SDK 35.
- APK build: `cd apps/android && ./gradlew :app:assembleDebug` produced
  `apps/android/app/build/outputs/apk/debug/app-debug.apk`.

## Protocol and loopback verification

Workspace tests cover:

- PCM16 encode/decode clamping and non-finite input.
- Token parsing, random generation and redacted debug output.
- Hello/accept authentication, wrong token rejection, tampered handshake
  rejection and nonce mismatch rejection.
- AES-GCM sealing/opening, header tampering, wrong key, duplicate and stale
  sequence rejection, 64-entry out-of-order acceptance, zero-sequence and
  malformed length rejection.
- UDP loopback handshake and block delivery, wrong-token timeout with server
  failure counters, and idle socket polling.
- Playback session parameter validation and producer clamp/drop accounting.

### Token generation and permissions

Command:

```sh
rm -f /tmp/opencode/p3.token
./target/release/avy-mic token --out /tmp/opencode/p3.token
stat -c '%a %n' /tmp/opencode/p3.token
```

Observed:

- Printed `wrote token (mode 0600) to /tmp/opencode/p3.token` and a
  64-character lowercase hex token (not reproduced here).
- `stat` reported mode `600`.
- `write_token_file` uses `create_new(true)`, so repeating the command with an
  existing path fails instead of overwriting a token file.

### Desktop tone sender to loopback receiver

Commands (using the generated token file):

```sh
./target/release/avy-mic receive \
  --listen 127.0.0.1:47800 \
  --token-file /tmp/opencode/p3.token \
  --output pipewire:alsa_output.platform-snd_aloop.0.analog-stereo \
  --duration-ms 2800 --stats-interval-ms 500

# started 0.4 s later
./target/release/avy-mic send-test \
  --peer 127.0.0.1:47800 \
  --token-file /tmp/opencode/p3.token \
  --tone-hz 1000 --level-dbfs -12 \
  --duration-ms 2000 --stats-interval-ms 500
```

Observed receiver session:

- Playback: PipeWire output 2 ch f32, 48000 Hz, block 480 frames, ring 3840
  frames (80 ms), prefill 960 frames (20 ms); backend callback block was
  256..256 frames.
- Sender: connected from an ephemeral port, tone 1000 Hz at -12.00 dBFS, sent
  200 blocks / 96000 frames / last sequence 200 in 2.00 s.
- Receiver final at 2.80 s: `datagrams=201 hello=1 accepted=1 handshake_fail=0
  audio_pkts=200 frames=96000 auth_fail=0 replay=0 invalid=0 unauthorized=0
  lost=0 seq=200`; `pushed=96000 dropped=0 buffered=0`; `played=96960`
  (includes 960 prefill frames); output peak `-12.00 dBFS`; `stream_errors=0`.
- Output callback average 0.005 ms, max 0.082 ms. Underrun total was 37184
  frames because playback ran silently before/after the 2 s stream and the
  receiver drained its ring at shutdown; during the active stream the buffered
  estimate stayed between 0 and 640 frames (0..13.33 ms), `dropped=0`.
- Both commands completed without error output.

This validates the Rust sender, handshake, AES-GCM framing, UDP receiver and
playback session with a known 1 kHz tone and confirms the output peak level
matches the requested -12.00 dBFS.

## Android emulator end-to-end test

APK install and launch:

```sh
adb -s emulator-5554 install -r apps/android/app/build/outputs/apk/debug/app-debug.apk
adb -s emulator-5554 shell pm grant com.avymic.app android.permission.RECORD_AUDIO
adb -s emulator-5554 shell am start -n com.avymic.app/.MainActivity
```

UI hierarchy dump confirmed:

- Desktop host field defaulted to `10.0.2.2`, UDP port to `47800`, and the
  session token field had `password=true` with 64 masking bullets after text
  entry.
- The app had Start/Stop controls and a status line. The microphone permission
  was granted; capture ran in a foreground worker thread while the activity was
  visible.

### Wrong-token rejection

The desktop receiver listened on `0.0.0.0:47800` (explicit LAN bind; the
emulator source address is not the host loopback) and the Android app was given
a token of 64 `1` hex characters (matching neither the receiver token nor a
valid handshake). Receiver output:

```text
final t=4.20s rx[datagrams=15 hello=15 accepted=0 handshake_fail=15 audio_pkts=0
frames=0 auth_fail=0 replay=0 invalid=0 unauthorized=0 lost=0 seq=0]
out[played=960 peak=-infdBFS ...] pushed=0 dropped=0 ... stream_errors=0
```

The app retried `HELLO` every 200 ms, the receiver rejected every tag, no
session was created and no audio packet was accepted. The app status line
reported `Error: handshake timed out` after its 3 s handshake timeout.

### Valid-token capture and playback

The receiver listened on `0.0.0.0:47800` with the generated token file and the
loopback sink as output, for 6 s. The app used host `10.0.2.2`, port `47800`
and the matching token. While running, the app status updated to
`Streaming · 3.6 s · 356 blocks · seq 356`. Receiver final at 6.00 s:

```text
final t=6.00s rx[datagrams=571 hello=1 accepted=1 handshake_fail=0
audio_pkts=570 frames=273600 auth_fail=0 replay=0 invalid=0 unauthorized=0
lost=0 seq=570] out[cb=1123 frames=287488 played=272480 underrun=15008
clipped=0 blk=256..256 peak=-84.29dBFS rms=-92.59dBFS cb_avg=0.004ms
cb_max=0.031ms] pushed=273600 dropped=0 buffered=2080 frames (43.33 ms)
stream_errors=0
```

An earlier 9 s run on the first debug build streamed 833 packets / 399840
frames and dropped 640 frames (1.33 blocks) when the 8-block ring filled,
showing that the fixed 80 ms ring without a jitter buffer can overflow under
scheduling jitter. The rebuilt 6 s run above had `dropped=0` and held 1952 to
2080 frames (40.67 to 43.33 ms) buffered.

Interpretation and limits:

- The Android app performed the HMAC-SHA256 hello/accept handshake against the
  Rust server, derived the identical AES-256-GCM key via HKDF-SHA256, captured
  PCM16 blocks with `AudioRecord` at 48 kHz mono and sent 570 authenticated
  audio packets (5.70 s of audio) with zero auth failures, replay drops,
  invalid packets, unauthorized packets or lost sequence numbers.
- The desktop receiver decrypted the blocks, pushed 273600 frames to the
  playback ring with `dropped=0`, and played 272480 frames on the loopback
  sink (the remainder is buffered audio plus the 960 prefill frames).
- The emulator virtual microphone delivered near-silence/dither: output peak was
  `-84.29 dBFS` and RMS `-92.59 dBFS`, not a known acoustic tone. The emulator
  log reported that its PulseAudio host-audio initialization failed, so host
  microphone content was not injected into the emulator. This run proves the
  Android capture loop, crypto interoperability, UDP transport, replay/AEAD
  validation and desktop playback consumption, but it does **not** prove
  physical microphone content or acoustic fidelity.

## Limitations of this validation

- No physical Android device was available; the Android path was exercised only
  on the x86_64 emulator with near-silent virtual input. Real microphone
  capture, permissions on a physical device, background/foreground service
  behavior, Doze/battery and Wi-Fi/LAN behavior are unverified.
- No acoustic or hardware round-trip latency measurement exists. Diagnostics
  report buffered-frame estimates and callback timings only.
- No packet-loss, reordering, duplication or network-jitter injection over a
  real network was performed; replay/window behavior is covered by unit tests
  and loopback integration tests.
- No Android instrumentation or JVM unit tests are included yet; validation was
  a debug APK build plus manual emulator UI automation (`adb shell input`,
  uiautomator dumps) and receiver log evidence.
- The desktop ring buffer is intentionally simple (8 blocks / 80 ms); the
  emulator run dropped 640 frames. A jitter buffer and backpressure policy are
  follow-up work.
- No Opus/compression, FEC, concealment or congestion control; protocol payload
  is about 795 kbps. Token distribution is manual and there is no forward
  secrecy (see ADR 0005). Handshake rate limiting, retransmission/replay
  handling and session identifiers were added later (2026-12-26, ADR 0005
  update).
- Numbers are from one machine and one debug/release build; they are evidence
  that the proof of concept works, not performance guarantees.
- The Android build was run locally, not in GitHub Actions CI.
