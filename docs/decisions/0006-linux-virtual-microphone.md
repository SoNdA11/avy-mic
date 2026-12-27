# ADR 0006: Linux virtual microphone strategy

- Status: Accepted
- Date: 2026-12-25

## Context

Phase 8 must route the mixed voice and soundboard virtual-microphone output to
Linux applications as a capture device. The desktop is PipeWire-first (ADR
0002), the workspace denies `unsafe_code`, keeps dependencies small, and already
has a CPAL playback path that opens PipeWire devices by identifier. The virtual
microphone must be created and removed with the process, without editing the
user's PipeWire configuration or requiring root.

## Options considered

1. **Native PipeWire stream client (`pipewire-rs`)**: one process and fine
   control over node properties, but adds a PipeWire client event loop and
   buffer-negotiation code to the workspace. A local prototype streaming with
   `media.class=Audio/Source/Virtual` hit `can't add port ... -28` in
   `pw_stream`; with `Audio/Source` the node started but did not produce audio
   in the tested capture setup. Making this reliable needs more investigation
   of stream flags, clocking and session-manager linking.
2. **Native `libpipewire-module-loopback` via a `pw-loopback` child process**:
   no new crate, creates a virtual source and virtual sink, but adds a managed
   helper process and in local tests its nodes stayed suspended and did not
   drive audio without extra links.
3. **PipeWire-Pulse modules via `pactl`**: `module-null-sink` creates a sink
   and `module-remap-source` exposes that sink's monitor as an
   `Audio/Source/Virtual` source. The existing CPAL playback session plays the
   virtual-microphone mix into the null sink. Validated locally: `avy-mic
   devices --host pipewire` listed the created sink and source, and a 440 Hz
   tone played into the sink was captured from the remap source with matching
   peak amplitude.

## Decision

Use option 3 for the Phase 8 implementation.

- When the virtual microphone is requested with `receive --virtual-mic`, the
  CLI loads a dedicated `module-null-sink` and `module-remap-source` through
  `pactl`, with names `avy_mic_sink` and `avy_mic_mic`, 48 kHz, 2 channels and
  descriptions `avy-mic-sink`/`avy-mic-mic`. The modules are unloaded on
  graceful shutdown via a drop guard in `apps/cli/src/virtual_mic.rs`.
- The existing CPAL playback path opens the created sink
  (`pipewire:avy_mic_sink`). The engine's `VirtualMic` (and shared `Both`)
  destination is pushed to that sink; the remap source is the microphone that
  other applications capture from. Local monitoring remains an independent
  playback device only when `--output` is also provided; without
  `--virtual-mic` the CLI keeps its local-only behavior.
- Unit tests cover local/virtual/both routing and `pactl` module-id parsing;
  real PipeWire capture and module cleanup are recorded in
  `docs/development/phase8-virtual-microphone.md`.
- The runtime dependency is `pactl` with `pipewire-pulse` running. If `pactl`
  is missing or a module fails to load, virtual-microphone setup returns a
  typed error and the meter/output remains silent rather than falling back to
  an unexpected device. `receive` aborts before opening any playback session.
- No new Rust crate and no `unsafe` code are introduced for this phase.

## Consequences

- Works with PipeWire's PulseAudio compatibility layer and needs no PipeWire
  configuration edits or elevated permissions.
- If `pipewire-pulse` restarts, the modules disappear and the CLI must report
  the stream failure; restarting the CLI recreates them.
- The null sink is visible to the user while streaming, and modules are
  cleaned up only on graceful shutdown (a crash may leave modules until the
  Pulse server restarts or the user unloads them).
- Latency includes the null-sink/remap loopback in addition to the engine ring
  buffer; exact latency is not yet measured.
- Replacing the Pulse-module path with a native PipeWire stream remains future
  optimization work if the compatibility layer or helper binary becomes a
  constraint.

## 2026-12-27 update

The source is now named `avy_mic` with the description `avy-mic`. Applications
showed the previous description as "avy-mic-mic". Programs that stored the old
device need to select it again.
