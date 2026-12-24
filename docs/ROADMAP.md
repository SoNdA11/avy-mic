# Roadmap

Current milestone: **Phase 2 — Local audio proof of concept**
Phase 0 and Phase 1 are complete.

## Phases

| Phase | Scope | Status |
| --- | --- | --- |
| 0 | Repository assessment | Completed |
| 1 | Core foundation | Completed |
| 2 | Local audio proof of concept | Next |
| 3 | Network streaming | Pending |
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
- [x] Tests (17) and CI workflow (formatting, clippy, tests, dependency audit).
- [x] `AGENTS.md`, `README.md`, `PROJECT_CONTEXT.md`, `ROADMAP.md`, ADR 0001.

Acceptance criteria met: workspace builds, tests pass, public contracts are
coherent, no unnecessary crates, verification commands pass.

## Phase 2 — Local audio proof of concept (next)

- [ ] Evaluate audio I/O access on Linux (CPAL candidate, PipeWire target) and
      record the decision in an ADR.
- [ ] Enumerate input and output devices.
- [ ] Capture microphone audio into fixed-size float32 blocks.
- [ ] Process blocks in the callback with no heap allocation and no blocking.
- [ ] Play processed audio locally.
- [ ] Provide diagnostics: sample rate, buffer size, latency, underruns.
- [ ] Document hardware, measurements and limitations.

Acceptance criteria:

- Local capture -> processing -> playback demonstrated on Linux.
- No uncontrolled allocations in the processing path.
- Basic diagnostics available.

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
- No reproducible audio fixtures or benchmark harness exists yet.
