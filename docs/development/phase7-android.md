# Phase 7 Android validation

Date: 2026-12-25

## Environment

- Host: Linux x86_64, PipeWire 1.6.12 with the ALSA loopback sink
  `pipewire:alsa_output.platform-snd_aloop.0.analog-stereo` (2 ch, 48000 Hz,
  f32) for playback verification.
- Android: emulator 36.3.10.0, AVD `avymic` on
  `system-images/android-36.1/google_apis_playstore/x86_64` (Android 16 /
  API 36), KVM acceleration, headless, `-allow-host-audio`.
- Build: Gradle wrapper 8.14.3 with JetBrains Runtime 21.0.11, AGP 8.13.0,
  Kotlin 2.2.20, compile SDK 36, min SDK 26, target SDK 35. The system default
  JDK 27 is unsupported by Gradle 8.14.3; JDK 21 was used.
- Desktop CLI: release build of `avy-mic` with the loopback sink as output.

## Build, JVM tests and instrumentation test

Commands:

```sh
cd apps/android
JAVA_HOME=/path/to/jdk21 ANDROID_HOME=/path/to/Android/Sdk \
  ./gradlew :app:testDebugUnitTest :app:assembleDebug --no-daemon
JAVA_HOME=/path/to/jdk21 ANDROID_HOME=/path/to/Android/Sdk \
  ./gradlew :app:connectedDebugAndroidTest --no-daemon
```

Observed:

- `:app:testDebugUnitTest :app:assembleDebug` succeeded; 4 JVM tests in
  `SoundboardControlTest` passed; debug APK produced at
  `apps/android/app/build/outputs/apk/debug/app-debug.apk`.
- `:app:connectedDebugAndroidTest` installed and ran 1 instrumentation test on
  `avymic(AVD) - 16`: `MicStreamerTest.streamsControlsAndSurvivesServerRestart`
  passed (0 failures, 0 errors, 0 skipped; 1.631 s test time).
- `MicStreamerTest` runs an in-process `FakeProtocolServer` on the device that
  verifies HMAC-SHA256 `HELLO` and replies with `ACCEPT`, counts authenticated
  `AUDIO` and peer-matched `CONTROL` packets from the active peer address, then
  closes and rebinds on the same port to force a reconnect. It asserts:
  - initial handshake and at least 5 audio packets;
  - `CONTROL` packets for `pad1` play, `pad1` stop and stop-all (empty pad id)
    sent through the active streaming socket;
  - a new handshake and resumed audio after the server restarts;
  - `Stopped` status after `stop()`.

## Emulator end-to-end validation

The release receiver listened on `0.0.0.0:47800` (explicit bind for the
emulator source address) with the generated token file and loopback output.
The debug APK was installed with `adb install -r`; microphone and notification
permissions were granted; the app used desktop host `10.0.2.2`, port `47800`
and the matching 64-character hex token. UI interaction used `adb shell input`
and `uiautomator` hierarchy dumps.

### Streaming and remote soundboard

Timeline (local wall clock):

- `13:24:27`: Start tapped in the app.
- `13:24:33`: Play, Stop pad and Stop all tapped in the app.
- `13:24:33`: Home pressed; the activity moved to the background while the
  foreground service kept capturing.

First receiver session (10 s of capture before it was stopped):

```text
stats t=6.00s rx[datagrams=82 hello=1 accepted=1 handshake_fail=0
audio_pkts=81 frames=38880 auth_fail=0 replay=0 invalid=0 unauthorized=0
lost=0 seq=81 ctrl_pkts=0 ctrl_actions=0] ...
out[... peak=-84.29dBFS rms=-101.59dBFS ...] pushed=38880 dropped=0 ...
stats t=10.00s rx[datagrams=484 hello=1 accepted=1 handshake_fail=0
audio_pkts=481 frames=230880 ... seq=481 ctrl_pkts=2 ctrl_actions=2] ...
out[... peak=-6.02dBFS rms=-35.95dBFS ...]
stats t=11.01s rx[datagrams=587 hello=2 accepted=2 handshake_fail=0
audio_pkts=582 frames=279360 ... seq=84 ctrl_pkts=3 ctrl_actions=3] ...
out[... peak=-6.02dBFS ...]
```

- `hello=1 accepted=1` and increasing `audio_pkts` confirm authenticated
  streaming from the Android emulator to the Rust receiver.
- Three control actions were received (`ctrl_pkts=3 ctrl_actions=3`), matching
  Play, Stop pad and Stop all from the app.
- The second `hello=2 accepted=2` at t=11 s is the periodic 5 s session refresh
  handshake; the audio sequence resets with the fresh session as specified by
  protocol v1.
- After Play, output peak rose from the near-silent microphone level
  (`-84.29 dBFS`) to the generated soundboard tone level (`-6.02 dBFS`),
  showing the control handler triggered `pad1` in the receiver's soundboard.
- With the app backgrounded, `dumpsys activity services com.avymic.app` showed
  `MicForegroundService` with `isForeground=true`, microphone foreground type
  (`types=0x00000080`) and an ongoing notification, and audio packets continued
  arriving at the receiver.

### Reconnection after receiver restart

The first receiver was killed and a second receiver was started on the same
address/port 2 s later. Second receiver log:

```text
stats t=1.00s rx[datagrams=101 hello=1 accepted=1 handshake_fail=0
audio_pkts=100 frames=48000 ... unauthorized=0 lost=0 seq=100] ...
stats t=6.00s rx[datagrams=602 hello=2 accepted=2 handshake_fail=0
audio_pkts=600 frames=288000 ... seq=86] ...
final t=18.00s rx[datagrams=1804 hello=4 accepted=4 handshake_fail=0
audio_pkts=1800 frames=864000 ... seq=284] ... dropped=3328 ...
```

- The app detected the broken session (send error/reconnect loop) and
  re-handshook with the new receiver within about 1 s; audio resumed with no
  auth/replay/invalid/unauthorized/lost packets.
- The remaining `hello=2..4`/`accepted=2..4` events are periodic 5 s refreshes.
- The 8-block playback ring dropped 3328 frames (6.9 blocks) during receiver
  startup and none afterwards; the earlier receiver run dropped 3808 frames
  over 14 s. This is the known fixed-ring jitter/overflow limitation, not an
  Android protocol failure.
- With the receiver stopped, the app status read
  `handshake timed out · reconnecting in 5.0s` after its first failed
  reconnection retry, and later retries used the exponential backoff.

### Stop action

The app was stopped from the foreground notification action rather than the
activity:

- Expanding the avy-mic notification showed a `Stop` button.
- Tapping it removed the `MicForegroundService` service record
  (`dumpsys activity services com.avymic.app` returned no service) and the
  activity status returned to `Stopped`.

## Limitations

- Validation used only the x86_64 Android emulator, whose virtual microphone
  input is near-silence (`-84.29 dBFS`). Physical-device microphone capture,
  acoustic content, real Wi-Fi/LAN jitter, battery/Doze behavior and
  physical-device background capture remain unvalidated.
- The receiver's fixed 8-block (80 ms) playback ring overflowed under emulator
  scheduling jitter as recorded above; a jitter buffer/backpressure policy is
  future work.
- `CONTROL` packets remain unauthenticated in protocol v1 and are bound only by
  the active session peer address (ADR 0005).
- The Android CI job is defined but has not run on GitHub Actions yet; all
  Android verification above ran locally.
