# ADR 0010: Opus with in-band FEC

- Status: Accepted
- Date: 2026-12-27
- Supersedes ADR 0004

## Context

PCM16 needs about 800 kbit/s and offers nothing to repair a lost packet except
repeating the previous block, which is audible. ADR 0004 deferred a compressed
codec until the transport was proven.

## Decision

- Opus is the default codec: 48 kbit/s, 10 ms, VOIP mode, voice signal, in-band
  FEC. The encoder assumes at least 10 % loss so that FEC data is always
  present, and more when the receiver reports it. PCM16 stays selectable.
- The receiver decides per packet by the authenticated codec identifier; no
  negotiation is needed.
- A missing block is decoded from the FEC data of its successor when that has
  arrived, otherwise by the Opus concealment.
- **Rust:** `opusic-c`, which bundles libopus. It keeps `unsafe` outside this
  workspace. It is isolated in `avy-mic-codec`.
- **Android:** libopus 1.5.2 is compiled with the NDK from the official archive,
  pinned by SHA-256, behind a four-function JNI wrapper. `MediaCodec` was
  rejected because its Opus encoder exposes neither FEC nor low delay.

## Evidence (2026-12-27)

- Speech with every tenth packet missing, compared with the lossless decode: SNR
  18.8 dB with FEC, 8.3 dB with concealment only.
- Physical phone through a relay with 5 % loss and up to 40 ms added jitter:
  191 of 203 lost packets had FEC data available; no interruption.
- Encoding 5 s of audio on the phone takes well below a quarter of real time
  (instrumentation test limit).

## Consequences

- Building needs CMake and a C compiler; the Android build also needs the NDK
  and downloads libopus once.
- FEC distorts pure test tones. Use speech, or a loss-free run, to judge level
  accuracy.
