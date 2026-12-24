# Roadmap

Current milestone: **Phase 3 — Network streaming** (planning)
Phases 0, 1 and 2 are complete.

## Phases

| Phase | Scope | Status |
| --- | --- | --- |
| 0 | Repository assessment | Completed |
| 1 | Core foundation | Completed |
| 2 | Local audio proof of concept | Completed |
| 3 | Network streaming | Next |
| 4 | Voice Studio | Pending |
| 5 | Mixer and routing | Pending |
| 6 | Soundboard | Pending |
| 7 | Android application | Pending |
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
- [x] Tests (32 total across workspace) and CLI commands `devices` / `monitor`.

Acceptance criteria met: Local capture -> processing -> playback demonstrated on
Linux (PipeWire loopback with injected tone, gain and clipping verified; ALSA
host startup verified); no uncontrolled allocations in the processing path by
construction and unit-tested block assembly; basic diagnostics available.
Measurements are software-side (buffer estimate and callback timing), not
hardware round-trip latency.

## Phase 3 — Network streaming (next)

- [ ] Evaluate transport, codec and threat model; record ADRs.
- [ ] Define protocol framing for PCM/processed blocks.
- [ ] Android capture -> Linux desktop playback proof of concept.
- [ ] Authenticated session setup (no unauthenticated remote microphone).

## Top risks and blockers

- Windows virtual microphone driver (WDM/WaveRT, WDK, signing, installation) is
  unvalidated and needs a Windows environment.
- PipeWire virtual microphone strategy is not investigated yet.
- Android background capture, foreground service and battery behavior need
  hardware testing.
- Noise suppression choice (RNNoise vs WebRTC) needs fixtures and a
  quality/latency/CPU comparison.
- Transport, codec and threat model decisions are pending (ADRs required).
- Frontend tooling for Tauri/React/TypeScript is not selected yet.
- No resampling in the engine yet; devices fixed to non-engine rates are
  rejected.
- No acoustic/hardware round-trip latency measurement exists yet.
- No reproducible audio fixtures shared across machines or benchmark harness
  exists yet.
