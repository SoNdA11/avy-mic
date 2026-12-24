# ADR 0002: Local audio I/O and monitor pipeline

- Status: Accepted
- Date: 2026-12-24

## Context

Phase 2 needs a Linux local proof of concept: enumerate input and output
devices, capture microphone audio into fixed-size `f32` blocks, process the
blocks without heap allocation or blocking in real-time callbacks, play the
result locally and expose diagnostics for buffer behavior and latency.

PipeWire is the primary Linux target; ALSA is the required fallback when
PipeWire is unavailable. The workspace denies `unsafe_code`, keeps dependencies
small, and plans Windows and Android targets later. Windows and Android are not
validated by this decision.

## Options considered

1. Call PipeWire and ALSA directly through FFI crates (`pipewire-rs`,
   `alsa`). Most control over the graph, but two backends, two device models and
   significantly more code and unsafe surface for a proof of concept.
2. Use CPAL with its native PipeWire host (`pipewire` feature) and ALSA host.
   One safe Rust device/stream API, native PipeWire nodes and a tested ALSA
   fallback. CPAL reports device-specific callback sizes and sample formats that
   the engine must normalize.
3. Use `cpal` with PulseAudio or ALSA only. Rejected because PipeWire is the
   primary Linux target and ALSA-only lacks PipeWire graph integration.

Option 2 was selected.

## Decision

- `crates/avy-mic-audio-io` depends on `cpal` 0.18 with the `pipewire` feature
  for Linux. `cpal::default_host()` selects PipeWire when available and falls
  back to PulseAudio or ALSA. An explicit `--host` value (`pipewire`, `alsa`)
  selects a host directly; explicit device identifiers use the
  `<host>:<device>` format.
- Device enumeration reports host availability, default devices, supported
  directions, default input/output formats and stable device identifiers.
- The engine pipeline format is mono `f32` at the configured engine sample rate
  (default 48 kHz) with fixed blocks of `frames_per_block` frames (default 480,
  valid range 16..=8192). Devices that cannot operate at the engine sample rate
  or fixed block size are rejected with typed errors; resampling is deferred.
- Capture callbacks convert interleaved device samples (all CPAL sample formats
  handled by the conversion layer) to mono by averaging channels, replace
  non-finite samples with silence, and assemble fixed-size processing blocks in
  a preallocated `Vec<f32>` owned by the callback closure. Completed blocks get
  linear gain and full-scale clamping (`[-1.0, 1.0]`, clipped frames counted),
  then are pushed into the ring buffer in one slice.
- The capture-to-playback buffer is a bounded lock-free FIFO queue from
  `crossbeam-queue` 0.3 (`ArrayQueue<f32>`), capacity `ring_blocks *
  frames_per_block` frames (default 3840 frames / 80 ms), used with one producer
  and one consumer and prefilled with `prefill_blocks` blocks of silence (default
  2 of 8 blocks / 20 ms). Playback callbacks pop one frame per output frame,
  duplicate it across output channels, count underruns and convert to the device
  sample format. `ringbuf` 0.6.1 was evaluated first and rejected because its
  sources use `let` chains that do not compile on the workspace MSRV 1.85;
  `crossbeam-queue` 0.3.14 declares MSRV 1.60 and exposes only safe APIs.
- Backend callback block sizes are treated as variable. On the measured
  PipeWire host, `BufferSize::Fixed(480)` sets the node latency request but the
  graph delivered 256-frame callbacks; on ALSA loopback it delivered 480-frame
  callbacks. The fixed engine block size is guaranteed inside the capture
  callback by the block assembler, not by the backend driver.
- Diagnostics use relaxed atomics updated from callbacks: callback and
  processed-block counts, captured/pushed/dropped/invalid/played/underrun/clipped
  frames, callback block size range, peak and fixed-point sum-of-squares (RMS)
  levels, callback elapsed time via `Instant`, estimated buffered frames and
  latency, and stream error count. No locks, logging or allocation occur in data
  callbacks. Backend error callbacks only increment an atomic counter.
- The CLI (`apps/cli`, package `avy-mic-cli`, binary `avy-mic`) uses `clap` 4
  derive for `devices` and `monitor` commands. `monitor` supports explicit host
  and device selection, gain in dB, ring/prefill blocks, run duration and
  statistics interval.

## Consequences

- One device and stream layer works on Linux PipeWire and ALSA without unsafe
  code in avy-mic. PipeWire system headers (`libpipewire`, `libspa`, `clang`)
  and ALSA headers (`libasound2-dev`) are build dependencies on Linux.
- The fixed-block contract is enforced by avy-mic, so future DSP stages can
  consume 480-frame blocks regardless of the backend callback size.
- Without resampling, devices that only expose non-engine rates are rejected.
  This is acceptable for Phase 2 and must be revisited before broader device
  support.
- Estimated `buffered_frames` is derived from pushed and played frame counters
  rather than reading ring occupancy directly; it is an approximation, not a
  hardware round-trip latency measurement.
- Callback timing uses `Instant` inside the data callback for diagnostics; on
  Linux this uses the vDSO clock and does not block, but it adds a small
  measurement overhead.
- Ctrl-C terminates the CLI immediately without printing the final summary;
  `--duration-ms` provides deterministic, clean shutdown for measurements.
- Windows and Android backends are not validated by this ADR.
