# Phase 8 Linux virtual microphone validation

Date: 2026-12-25

## Environment

- Host: Linux 7.3.9-arch1-1 x86_64, PipeWire 1.6.12 with WirePlumber 0.5.21
  and the PulseAudio 15 compatibility layer (`pipewire-pulse`).
- Tools: `pactl`, `pw-cat`, `pw-dump`, `avy-mic` release build
  (`cargo build --release -p avy-mic-cli --locked`).
- Virtual microphone strategy: ADR 0006 (`pactl` loads `module-null-sink`
  `avy_mic_sink` and `module-remap-source` `avy_mic_mic`; the CPAL PipeWire host
  plays the processed mix into `pipewire:avy_mic_sink`; applications capture
  from `avy_mic_mic`).
- Local monitoring device for the combined test: ALSA loopback sink
  `pipewire:alsa_output.platform-snd_aloop.0.analog-stereo`.

## Unit tests

`cargo test --workspace --all-features --locked` passes 66 tests, including 4 in
`avy-mic-cli`:

- `stream::tests::routing_selects_destinations`: local-only, virtual-only and
  both routing map to the mixer and soundboard destinations.
- `virtual_mic::tests::parses_module_ids_with_whitespace`.
- `virtual_mic::tests::rejects_invalid_module_ids`.
- `virtual_mic::tests::sink_device_id_matches_created_sink`.

## Virtual microphone voice path

Receiver:

```sh
./target/release/avy-mic receive \
  --listen 127.0.0.1:47800 \
  --token-file /tmp/opencode/avy-mic-phase8.token \
  --virtual-mic \
  --ring-blocks 16 --prefill-blocks 4 \
  --duration-ms 5500 --stats-interval-ms 1000
```

While the receiver was active, `pactl list short sources` listed
`avy_mic_sink.monitor` (2 ch, 48000 Hz, RUNNING) and `avy_mic_mic`
(2 ch, 48000 Hz, IDLE). Capturing with a real PipeWire client:

```sh
pw-cat -r --raw --rate 48000 --channels 1 --channel-map MONO --format f32 \
  --target avy_mic_mic /tmp/opencode/p8_cap.f32
```

Sender (started after capture):

```sh
./target/release/avy-mic send-test \
  --peer 127.0.0.1:47800 \
  --token-file /tmp/opencode/avy-mic-phase8.token \
  --tone-hz 1000 --level-dbfs -12 \
  --duration-ms 3000 --stats-interval-ms 1000
```

Observed:

- Receiver session:
  `virtual microphone: sink=avy_mic_sink source=avy_mic_mic`;
  `virtual-mic: host=pipewire output=pipewire:avy_mic_sink "avy-mic-sink"
  (2 ch f32) rate=48000 Hz block=480 frames ring=7680 frames (160.0 ms)
  prefill=1920 frames (40.0 ms)`.
- Sender sent 300 blocks (144000 frames); receiver final:
  `hello=1 accepted=1 audio_pkts=300 frames=144000 auth_fail=0 replay=0
  invalid=0 unauthorized=0 lost=0`, `out[played=145920 underrun=117504
  clipped=0 ... peak=-12.00dBFS rms=-17.63dBFS]`, `pushed=144000 dropped=0`,
  `stream_errors=0`, `mixer_vm=-12.00dBFS`.
- Captured file: 261632 mono f32 samples, 143620 samples above `1e-4`, peak
  `0.251190` (`-12.00 dBFS`). A 4800-sample window after the first active
  sample measured magnitude `0.105165` at 1000 Hz versus `0.000462` at 500 Hz
  and `0.000831` at 1500 Hz.
- After shutdown, `avy_mic_mic`, `avy_mic_sink` and both loaded Pulse modules
  were gone.

## Virtual microphone soundboard path

A temporary protocol client connected to the same receiver, sent 250 silence
blocks and `CONTROL_PLAY` for `pad1` at block 50 while `pw-cat` captured
`avy_mic_mic`.

Observed:

- Receiver final: `hello=1 accepted=1 audio_pkts=250 frames=120000`,
  `ctrl_pkts=1 ctrl_actions=1`, `auth_fail=0 replay=0 invalid=0 unauthorized=0
  lost=0`, `out[peak=-6.02dBFS ...]`, `pushed=120000 dropped=0`.
- Captured file: 214016 mono f32 samples with exactly 480 samples above `0.1`
  (a 10.0 ms burst around 0.707 s), peak `0.500000` (`-6.02 dBFS`), matching
  the registered `pad1` sound (480 frames of 0.5) routed to the virtual mic.

## Combined virtual microphone and local monitoring

Receiver with both destinations:

```sh
./target/release/avy-mic receive \
  --listen 127.0.0.1:47800 \
  --token-file /tmp/opencode/avy-mic-phase8.token \
  --virtual-mic \
  --output pipewire:alsa_output.platform-snd_aloop.0.analog-stereo \
  --ring-blocks 16 --prefill-blocks 4 \
  --duration-ms 4500 --stats-interval-ms 1000
```

With a 250-block 1000 Hz `-12 dBFS` `send-test` stream and simultaneous
`pw-cat` capture from `avy_mic_mic`:

- Receiver opened both `playback` (local loopback sink) and `virtual-mic`
  (`pipewire:avy_mic_sink`) sessions and printed `vm_out[...]` plus
  `local_out[...]` statistics.
- Final: `audio_pkts=250 frames=120000`; both outputs reported
  `played=121920`, `peak=-12.00dBFS`, `pushed=120000`, `dropped=0`,
  `stream_errors=0`, and both mixer meters reported `-12.00dBFS`.
- Captured virtual microphone file: 213760 samples, peak `0.251190`
  (`-12.00 dBFS`). Modules were removed after shutdown.

## Missing `pactl` behavior

Running the same receiver with an empty `PATH` produced:

```text
error: failed to run `pactl load-module module-null-sink`: No such file or directory (os error 2)
exit=1
```

No local fallback output was opened and no session was started.

## Limitations

- Requires `pactl` and a running `pipewire-pulse` (or PulseAudio-compatible
  server); there is no native `pipewire-rs` streaming implementation yet.
- Virtual microphone latency through the null sink/remap source was not
  measured; reported buffering is the engine queue estimate only.
- An unclean crash can leave the two Pulse modules loaded until the server
  restarts or the user unloads them; graceful shutdown removes them.
