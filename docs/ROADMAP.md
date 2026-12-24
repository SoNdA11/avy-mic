# Roadmap

Current milestone: **Phase 7 — Android application** (in progress).
Phases 0, 1, 2 and 3 are complete.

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
| 7 | Android application | In progress |
| 8 | Linux integration (PipeWire, virtual microphone) | Pending |
| 8 | Linux integration (PipeWire, virtual microphone) | Pending |
| 9 | Windows proof of concept (virtual microphone driver) | Pending |
| 10 | Desktop application | Pending |
| 11 | Advanced features | Pending |
| 12 | Stabilization | Pending |

Order may change based on technical risk and dependencies.

## Completed — Phase 1

- [x] Cargo workspace: resolver 3, edition 2024, MSRV 1.85, `unsafe_code`
      denied, `missing_docs` enabled in library crates.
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

## Completed — Phase 4

- [x] `avy-mic-voice`: voice analysis, DSP primitives (HPF, compressor, limiter,
      noise gate), per-profile chains, deterministic adaptive controller, voice
      features, de-esser, noise suppression stub and NS evaluation.
- [x] `avy-mic-mixer`: channels with gain/mute/solo, per-destination routing
      (virtual mic / local / both), peak metering.
- [x] `avy-mic-soundboard`: in-memory sounds, pads with trigger modes
      (one-shot/hold/loop), per-pad gain and destination routing, mixing into
      independent destinations, separate from voice processing.
- [x] CLI: `receive` integrates jitter buffer + mixer + soundboard with
      control-message handling and stream stats.
- [x] CLI: `soundboard-play` plays a generated tone through the soundboard engine.

## In progress — Phase 7 (Android application)

- [x] `MicForegroundService` with microphone foreground type and continuous
      notification; `MainActivity` wired to Start/Stop the service.
- [ ] APK build verification blocked by environment: only JDK 11 and JDK 27
      installed; AGP 8.13/Gradle 8.14/Kotlin 2.2 require JDK 17+ (JDK 21
      previously used is no longer available).
- [ ] Remote soundboard UI trigger messages, reconnection, and instrumentation
      tests pending.

## Top risks and blockers

- Physical Android device capture, background/foreground service behavior and
  real Wi-Fi/LAN jitter/battery behavior are unvalidated; emulator virtual input
  was near-silence.
- UDP path has no jitter buffer, packet loss concealment or FEC; the 8-block
  playback ring overflowed in one 9 s emulator run (640 frames dropped).
- Windows virtual microphone driver (WDM/WaveRT, WDK, signing, installation) is
  unvalidated and needs a Windows environment.
- PipeWire virtual microphone strategy is not investigated yet.
- Noise suppression choice (RNNoise vs WebRTC) needs fixtures and a
  quality/latency/CPU comparison.
- Frontend tooling for Tauri/React/TypeScript is not selected yet.
- No resampling in the engine yet; devices fixed to non-engine rates are
  rejected.
- No acoustic/hardware round-trip latency measurement exists yet.
- No reproducible audio fixtures shared across machines or benchmark harness
  exists yet.
- Security follow-ups: no forward secrecy/rekeying, no handshake rate limiting,
  replayed valid hello can reset the active session.
- Android CI job is defined but has not run on GitHub Actions yet.
