# Roadmap

Current milestone: **Phase 12 — Stabilization**. Everything that can be built and
tested on Linux and Android is implemented. Phase 9 continues on a
Windows computer.

## Phases

| Phase | Scope | Status |
| --- | --- | --- |
| 0 | Repository assessment | Completed |
| 1 | Core foundation | Completed |
| 2 | Local audio proof of concept | Completed |
| 3 | Network streaming | Completed |
| 4 | Voice Studio | Completed |
| 5 | Mixer and routing | Completed |
| 6 | Soundboard | Completed |
| 7 | Android application | Completed |
| 8 | Linux integration (PipeWire, virtual microphone) | Completed |
| 9 | Windows proof of concept (virtual microphone driver) | Next, on a Windows computer |
| 10 | Desktop application | Completed |
| 11 | Advanced features | Completed |
| 12 | Stabilization | In progress |

Order may change based on technical risk and dependencies.

## Completed — Phase 1

- [x] Cargo workspace: resolver 3, edition 2024, MSRV 1.85 (raised to 1.88 in
      ADR 0007), `unsafe_code` denied, `missing_docs` enabled in library crates.
- [x] `avy-mic-audio`: validated `SampleRate`, `ChannelCount`, `SampleFormat`,
      `AudioFormat`, `AudioFormatError` with serde support.
- [x] `avy-mic-core`: TOML `AppConfig` (logging and audio sections), strict field
      validation, typed `ConfigError`.
- [x] `avy-mic-core`: tracing-based `init_logging` with typed `LoggingError`.
- [x] Tests and CI workflow (formatting, clippy, tests, dependency audit).
- [x] `AGENTS.md`, `README.md`, `PROJECT_CONTEXT.md`, `ROADMAP.md`, ADR 0001.

Acceptance criteria met: workspace builds, tests pass, public contracts are
coherent, no unnecessary crates, verification commands pass.

## Completed — Phase 2

- [x] Evaluate audio I/O access on Linux (CPAL 0.18 native PipeWire host primary,
      ALSA fallback; `crossbeam-queue` for the bounded FIFO) and record the
      decision in ADR 0002.
- [x] Enumerate input and output devices (`avy-mic devices`, host selection,
      default markers and formats).
- [x] Capture microphone audio into fixed-size float32 blocks (capture callback
      assembles preallocated 480-frame blocks regardless of backend callback
      size).
- [x] Process blocks in the callback with no heap allocation and no blocking
      (preallocated block buffer, gain/clamp, lock-free queue, relaxed atomics).
- [x] Play processed audio locally (mono duplicated to device channels, sample
      format conversion across CPAL formats, underrun silence).
- [x] Provide diagnostics: sample rate, buffer size, callback block sizes,
      processed blocks, underruns/drops/clipping, buffered-frame/latency
      estimate, callback timing, peak/RMS levels, stream errors.
- [x] Document hardware, measurements and limitations in
      `docs/development/phase2-local-audio.md`.
- [x] Tests and CLI commands `devices` / `monitor`.

Acceptance criteria met: Local capture -> processing -> playback demonstrated on
Linux (PipeWire loopback with injected tone, gain and clipping verified; ALSA
host startup verified); no uncontrolled allocations in the processing path by
construction and unit-tested block assembly; basic diagnostics available.
Measurements are software-side (buffer estimate and callback timing), not
hardware round-trip latency.

## Completed — Phase 3

- [x] Evaluate transport, codec and threat model; record ADRs 0003
      (`0003-transport.md`), 0004 (`0004-codec.md`) and 0005
      (`0005-threat-model.md`).
- [x] Define protocol v1 framing for PCM blocks: fixed-size hello/accept/audio
      packets, token HMAC handshake, HKDF key schedule, AES-256-GCM audio,
      replay window and PCM16LE conversion (`docs/protocol-v1.md`).
- [x] Implement `avy-mic-protocol` (pure framing/crypto/PCM/replay) and
      `avy-mic-stream` (blocking UDP receiver/sender with typed errors and
      counters).
- [x] Add playback-only session API in `avy-mic-audio-io` and CLI commands
      `token`, `receive` and `send-test` (loopback bind by default; token file
      mode 0600).
- [x] Android Compose app (`apps/android`) with `AudioRecord` 48 kHz mono PCM16
      capture, JCA HMAC/HKDF/AES-GCM interop and in-memory token; debug APK
      builds with Gradle 8.14.3 / AGP 8.13.0 / Kotlin 2.2.20.
- [x] Verify desktop loopback tone streaming and Android emulator capture ->
      desktop playback, wrong-token rejection and authentication.
- [x] Document environment, measurements and limitations in
      `docs/development/phase3-streaming.md`.

Acceptance criteria met with documented limitations: protocol and session
authentication are implemented and tested; a 1 kHz -12 dBFS tone streamed from
the CLI to the desktop loopback sink with output peak -12.00 dBFS and no
auth/replay/lost/dropped frames; Android emulator capture connected with the
token, rejected a wrong token (15 failed hellos, no session) and streamed 570
authenticated blocks over 6 s to desktop playback with no drops. The emulator
microphone was near-silent, so physical Android device capture, acoustic
content and real-LAN jitter remain unvalidated; no jitter buffer, Opus/FEC/PLC
or forward secrecy is included.

## Completed — Phases 4 to 6

Correction (2026-12-27): these phases were reported complete although the voice
chain was not connected to any application, its noise suppression was a stub and
the soundboard could only play a test tone. All three were finished on
2026-12-27.

- [x] `avy-mic-voice`: one chain with RNNoise, automatic gain, compressor and
      limiter, used by every session (ADR 0011).
- [x] `avy-mic-mixer`: gain, mute, solo, routing and meters.
- [x] `avy-mic-soundboard`: pads from WAV, MP3, FLAC, Ogg and AAC files with
      gain and looping.

## Completed — Phase 7 (Android application)

- [x] `MicForegroundService` with microphone foreground type and continuous
      notification; `MainActivity` wired to Start/Stop the service and the
      notification Stop action ends the session.
- [x] Remote soundboard UI sends `CONTROL` play/stop/stop-all messages through
      the active streaming socket, so the receiver's peer binding is preserved.
- [x] Automatic reconnection with exponential backoff (1 s to 5 s) after
      handshake, network or capture errors, plus periodic 5 s session refresh
      handshakes for silent network/receiver failures; Stop and notification
      action end the session.
- [x] Debug APK build, 4 JVM unit tests (soundboard control encoding) and
      1 instrumentation test (`MicStreamerTest`: streaming, CONTROL delivery,
      reconnect after server restart, stopped status) verified locally with
      JDK 21, Gradle 8.14.3, AGP 8.13.0 and Kotlin 2.2.20; the Android CI job
      has not run on GitHub Actions yet.
- [x] Emulator end-to-end validation with the Rust receiver: authenticated
      streaming, Play/Stop pad/Stop all (3 control actions, soundboard peak
      `-6.02 dBFS`), capture continuing in the background foreground service,
      notification Stop action, and reconnection after a receiver restart
      (resumed within ~1 s); evidence in
      `docs/development/phase7-android.md`.
- [x] Physical device validation (2026-12-27); evidence in
      `docs/development/phase12-physical-device.md`.

## Completed — Phase 8 (Linux integration: PipeWire, virtual microphone)

- [x] Investigate PipeWire virtual microphone strategy (PipeWire virtual
      source/sink client vs. module, permissions and app compatibility) and
      record the decision in ADR 0006: PipeWire-Pulse `module-null-sink` +
      `module-remap-source` via `pactl` for the first implementation, feeding
      the existing CPAL playback path into the created sink.
- [x] Route voice processing and soundboard mix to a virtual microphone
      device on Linux. `receive --virtual-mic` loads `avy_mic_sink` and
      `avy_mic_mic` with a drop guard, plays the virtual-microphone mix to
      `pipewire:avy_mic_sink` and optionally keeps an independent local output
      when `--output` is also given. Typed setup errors return without opening
      a fallback playback device.
- [x] Validate virtual microphone capture in a real PipeWire client: `pw-cat`
      captured the 1 kHz `-12.00 dBFS` voice path (`peak=0.251190`), the
      soundboard `pad1` pulse (`480` samples at `0.5`, `-6.02 dBFS` after one
      authenticated `CONTROL_PLAY`), and the dual local + virtual route; the
      Pulse modules were removed after each graceful shutdown. Evidence in
      `docs/development/phase8-virtual-microphone.md`.

Acceptance criteria met on Linux with documented limitations: processed voice
and soundboard audio route to a virtual microphone captured by a real PipeWire
client, local monitoring remains independent, module setup/cleanup is handled
by the CLI, and missing `pactl` fails with a typed error. Native PipeWire
streaming, virtual-microphone latency measurement and crash cleanup remain
follow-up work.

## Completed — Phase 10 (Desktop application)

- [x] Extract shared host crate `avy-mic-host` (`Routing`, `VirtualMic`,
  `SoundboardHandle`, `ReceiveConfig`, `ReceiveInfo`, `SessionSnapshot`,
  `ReceiveSession`, `HostError`) and move the CLI receive path and virtual
  microphone lifecycle onto it (ADR 0007).
- [x] Tauri 2 backend (`apps/desktop/src-tauri`, crate `avy-mic-desktop`) with
  `SessionManager`/`DesktopState`, dedicated `avy-mic-session` thread (5 ms
  poll), snapshot/error publication, drop-time thread join and PipeWire module
  cleanup, and commands `get_status`, `start_session`, `stop_session`,
  `trigger_pad`, `stop_pad`, `stop_all_pads`, `list_hosts`, `list_devices`,
  `generate_token`.
- [x] React 19 + TypeScript 5 + Vite 8 frontend with session configuration
  (listen, token show/hide/generate, routing, output device, host,
  ring/prefill), live diagnostics (500 ms polling), soundboard controls and
  audio-device browser; session token kept in memory only.
- [x] Dependency/toolchain updates required by Tauri: lockfile updated to
  patched `quick-xml` 0.42.0/`plist` 1.11.0/`time` 0.3.55, MSRV raised to 1.88,
  `cargo audit` exit 0 (no vulnerabilities; 9 transitive Tauri warnings
  documented).
- [x] Verification: workspace gate 73 tests passed + 1 ignored, desktop
  real-audio E2E passed with loopback output, frontend typecheck + 5
  node:test tests + Vite build passed, release binary built and launched under
  GNOME/Wayland with WebKit processes; evidence in
  `docs/development/phase10-desktop.md`.
- [x] CI workflow adds desktop job (npm typecheck/test/build + release build)
  and WebKitGTK/GTK Linux packages; GitHub Actions has not run yet.
- [x] Follow-ups (2026-12-27): `deb`/`rpm` packages, strict CSP, persistent
  settings and sound library, QR pairing, live voice settings, clean shutdown.

Acceptance criteria met on Linux with documented limitations: the desktop app
builds and launches, drives the same authenticated receive session as the CLI,
exposes live diagnostics/soundboard/devices and cleans up the virtual
microphone on stop; authentication/token handling remains in memory and no
remote endpoint is exposed by default. Windows/macOS desktop builds, installer
bundles and automated GUI click-through are not validated.

## Completed — Phase 11 (Advanced features)

Transport resilience slice completed 2026-12-26 (ADR 0008):

- [x] Adaptive block jitter buffer in `avy-mic-stream` (RFC 3550-style arrival
      jitter EWMA, target bounded by `prefill_blocks..=ring_blocks - 1`),
      sequence-ordered bounded reorder queue, late/duplicate/overflow counters
      and reset on a new authenticated handshake.
- [x] Simple packet loss concealment: up to three consecutive missing blocks
      replaced by attenuated repetitions of the last real block, longer gaps
      and post-underrun outages resynchronized to the next available block.
- [x] Output backpressure in `avy-mic-host`: blocks are pushed only when every
      active playback ring has room within the adaptive target, preventing
      partial-block drops and ring overflow during bursts.
- [x] Jitter diagnostics in `SessionSnapshot`, CLI `receive` stats and desktop
      `SnapshotDto`/Diagnostics panel; documentation and ADR 0008.
- [x] Tests and validation: 8 jitter buffer unit tests, raw UDP reordering/
      loss loopback test, workspace gate, loopback 200-block/96,000-frame CLI
      stream with `pushed=96000 dropped=0` and `reordered=0 dropped=0 plc=0
      skipped=0` (one underrun episode after the stream stopped), two desktop
      real-audio E2E tests including a perturbed stream (6/5 reorder, missing
      12 -> `reordered_blocks=1 concealed_blocks=1 lost_packets=1`), frontend
      typecheck/tests/build; evidence in
      `docs/development/phase11-transport-resilience.md`.

Handshake hardening slice completed 2026-12-26 (ADR 0005 update):

- [x] Handshake admission control in `avy-mic-stream`: per-source-IP and
      global token buckets before HMAC verification (`HandshakeLimits`,
      defaults burst 8 + 4/s per IP, burst 64 + 16/s global, 32 tracked IPs),
      `handshake_rate_limited` counter and `StreamReceiver::bind_with_limits`.
- [x] Accepted-handshake cache (last 64): same-address `HELLO` retransmission
      resends the cached `ACCEPT` without replacing the session
      (`handshake_retransmits`); cached nonce from another address is rejected
      (`handshake_replays`), preventing replayed valid hellos from resetting
      the active session. Legitimate fresh-nonce reconnect/refresh still
      replaces the session.
- [x] Session identifier/epoch: `SessionId` (16 hex chars derived from both
      nonces, receiver-local), `ReceiverStats.session_epoch`/`session_id`,
      `StreamReceiver::active_session_id`, host jitter reset on epoch change,
      CLI and desktop diagnostics/UI updated.
- [x] Tests and validation: 5 handshake-guard unit tests, 4 raw UDP loopback
      tests (retransmission idempotence, foreign-peer replay rejection, rate
      limiting, legitimate session rotation), 2 protocol tests, desktop E2E
      assertions, full workspace gate, loopback CLI stream with
      `accepted=1 rate_limited=0 replays=0 retransmits=0 epoch=1` and 200
      blocks/96,000 frames; evidence in
      `docs/development/phase11-handshake-hardening.md`.

Completed 2026-12-27:

- [x] Protocol v2: forward secrecy, authenticated and acknowledged controls,
      return channel, seamless key renewal (ADR 0009).
- [x] Opus with in-band FEC on both platforms (ADR 0010).
- [x] Jitter buffer sizing, latency recovery and clock drift compensation (ADR
      0008 update).
- [x] Android: Wi-Fi and wake locks, mute, level meter, pad list from the
      desktop, QR pairing, actionable connection errors.

Dropped: native `pipewire-rs` streaming. The module approach of ADR 0006 meets
the need, and stale modules are now removed automatically.

## In progress — Phase 12 (Stabilization)

- [x] Validation with a physical phone, including impaired network, background
      operation and reconnection.
- [x] Dependency audit without vulnerabilities.
- [ ] First CI run (needs a push).
- [ ] Release signing for APK and desktop packages (needs keys).
- [ ] Installation test of the packages on Debian/Ubuntu and Fedora.
- [ ] End-to-end latency measurement with an acoustic reference.

Acceptance criteria: all CI jobs pass and signed packages install and stream on
clean systems.

## Next — Phase 9 (Windows)

A virtual microphone on Windows is a signed kernel-mode audio driver. It needs
a Windows machine, the driver kit and a signing certificate. See
`docs/windows.md` for the port plan and a route without an own driver.

## Risks

- Tauri 2 depends on unmaintained and unsound crates without a reachable patched
  version (`glib`, `tao`, `unic-*`, `proc-macro-error`, `chrono`).
- Wi-Fi power saving and channel scans of the phone cause delays above 100 ms
  that the buffer can follow but not hide.
- The virtual microphone depends on `pactl` and `pipewire-pulse`.
