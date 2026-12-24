# Phase 2 local audio validation

Date: 2026-12-24

## Environment

- Host: Linux 7.3.9-arch1-1 x86_64, 11th Gen Intel Core i5-1135G7, 8 logical CPUs.
- Audio server: PipeWire 1.6.12 with WirePlumber 0.5.21 (`pactl info` reports
  PulseAudio 15.0.0 compatibility on PipeWire).
- Audio devices used: ALSA loopback card (`snd_aloop`, stereo analog loopback)
  and the laptop HDA device for enumeration only. Laptop speakers/headphones
  were not used for playback during tests.
- Toolchain: rustc 1.90.0, cargo 1.90.0. Measurements use a release build
  (`cargo build --release -p avy-mic-cli`).
- Tone fixture: 1 kHz stereo 48 kHz 16-bit WAV, amplitude 0.25
  (`-12.04 dBFS` peak), generated locally and played with
  `paplay --device=alsa_output.platform-snd_aloop.0.analog-stereo`.
- Signal injection note: in this PipeWire setup, the ALSA loopback capture
  source (`alsa_input.platform-snd_aloop.0.analog-stereo`) produced no samples
  for playback routed to the loopback sink. Tests therefore used the PipeWire
  host device `pipewire:alsa_output.platform-snd_aloop.0.analog-stereo` as both
  input and output; CPAL's PipeWire host captures the sink monitor when a sink
  device is used as input. The ALSA host was validated separately on
  `alsa:hw:CARD=0,DEV=0`.

## Device enumeration

`./target/release/avy-mic devices` reported available hosts `pipewire
(default), alsa`. PipeWire listed the default pseudo-devices (`sink_default`,
`input_default`, `output_default`), the loopback sink/source, HDA
outputs/microphones and a Chromium output, with direction flags, default
markers and default formats (`2 ch, 48000 Hz, f32`). `devices --host alsa`
listed ALSA devices (`null`, `pipewire`, `default`, loopback `hw`/`plughw`/
`sysdefault`, HDA variants) with their default formats (`f32` or `i32`).

## Results

### PipeWire baseline (silence, loopback sink input/output)

Command:

```sh
./target/release/avy-mic monitor --host pipewire \
  --input pipewire:alsa_output.platform-snd_aloop.0.analog-stereo \
  --output pipewire:alsa_output.platform-snd_aloop.0.analog-stereo \
  --duration-ms 1200 --stats-interval-ms 600
```

- Session: 2 ch f32 input/output, 48000 Hz, requested block 480 frames, queue
  3840 frames (80.0 ms), prefill 960 frames (20.0 ms), gain 0 dB.
- Backend callback size: 256..256 frames on both streams (PipeWire graph
  quantum), while the capture callback completed 118 fixed 480-frame blocks
  from 56832 captured frames.
- 222 callbacks per stream, 56832 frames each; dropped 0, underrun 0, clipped 0,
  stream errors 0.
- Callback time: input average 0.005 ms, max 0.025 ms; output average 0.004 ms,
  max 0.010 ms.
- Buffered estimate: 896 frames (18.67 ms) at 0.60 s, 768 frames (16.00 ms) at
  1.20 s.

### Capture and gain with injected tone

Capture with `--gain-db -60` (negligible loopback feedback), tone played at
0.7 s into a 2.6 s run:

- Input peak `-12.04 dBFS` (matches fixture peak), final RMS `-19.17 dBFS`
  (1 s tone in a 2.6 s window).
- Output peak `-72.04 dBFS`, final RMS `-79.17 dBFS` (input minus 60 dB gain).
- 484 callbacks, 123904 frames, 258 processed 480-frame blocks per stream;
  dropped 0, underrun 0, clipped 0, stream errors 0; callback blocks 256..256.
- Callback time: input average 0.006 ms, max 0.034 ms; output average 0.004 ms,
  max 0.021 ms. Buffered estimate 640..896 frames (13.33..18.67 ms).

Pass-through with `--gain-db -6`, tone played at 0.6 s into a 2.2 s run:

- Input peak `-12.04 dBFS`, final RMS `-20.72 dBFS`.
- Output peak `-18.04 dBFS`, final RMS `-26.72 dBFS` (exactly 6 dB below
  input).
- 410 callbacks, 104960 frames, 218 processed 480-frame blocks per stream;
  dropped 0, underrun 0, clipped 0, stream errors 0; buffered 512..704 frames
  (10.67..14.67 ms).
- Callback time: input average 0.005 ms, max 0.024 ms; output average 0.004 ms,
  max 0.019 ms.

### Clipping

`--gain-db 18` with the same tone played at 0.5 s into a 1.6 s run:

- Output peak clamped to `0.00 dBFS`; 51160 processed frames were clamped and
  counted in `clipped`.
- Input peak reached `1.94 dBFS` (float capture can exceed full scale because
  the monitor's own output was routed back through the loopback sink monitor).
- 297 callbacks, 76032 frames, 158 processed blocks; underrun 0, dropped 0,
  stream errors 0; buffered 768 frames (16.00 ms).

### ALSA fallback

Command:

```sh
./target/release/avy-mic monitor --host alsa \
  --input alsa:hw:CARD=0,DEV=0 --output alsa:hw:CARD=0,DEV=0 \
  --duration-ms 1200 --stats-interval-ms 600
```

- Selected 1 ch f32 on both streams (ALSA hw loopback default), 48000 Hz,
  requested block 480 frames.
- Backend callbacks were 480..480 frames (one fixed block per callback) and
  every callback completed one processing block: 119 input callbacks / 57120
  frames, 121 output callbacks / 58080 frames.
- Output played 57600 frames with one 480-frame underrun at startup (one block
  of prefill silence), then stabilized at 480 buffered frames (10.00 ms).
- Callback time: input average 0.009 ms, max 0.026 ms; output average 0.007 ms,
  max 0.017 ms. Stream errors 0.

### Error handling and shutdown

Verified typed error output and exit code 1 for: frames per block outside
16..=8192, unknown device, device host mismatch, unknown host, invalid ring
prefill, non-finite gain, unsupported sample rate, and device without the
requested rate (8000 Hz). Clap rejects out-of-range sample rates with exit
code 2. `timeout -s INT 1 ./target/release/avy-mic monitor ...` terminated on
SIGINT without hanging, without callback error logs and without leaving
PipeWire links behind.

## Limitations of these measurements

- Callback times and buffered-frame estimates are software-side diagnostics, not
  acoustic or hardware round-trip latency measurements. No physical loopback
  cable or acoustic measurement was performed.
- Numbers are from one machine and one release build; they are evidence that
  the pipeline works, not performance guarantees.
- The PipeWire graph delivered 256-frame callbacks even with a requested
  480-frame fixed buffer; fixed 480-frame engine blocks are produced by the
  capture assembler, and callback sizes are reported in diagnostics.
- ALSA loopback was validated only with silence; signal pass-through was
  validated on PipeWire.
- Windows and Android were not built or tested.
