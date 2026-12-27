# ADR 0011: Voice chain with RNNoise

- Status: Accepted
- Date: 2026-12-27

## Context

`avy-mic-voice` contained an analysis and adaptation framework that no
application used, and its noise suppression evaluation returned fixed numbers.
Received audio was played unprocessed.

## Decision

The crate was reduced to one `VoiceProcessor` that every session uses:

high-pass → RNNoise → automatic gain → compressor → manual gain → limiter

- **RNNoise** through the pure Rust port `nnnoiseless`. It works on 10 ms blocks
  at 48 kHz, exactly the engine format, and ships its model. WebRTC's
  suppressor would add a large C++ build.
- The automatic gain adapts only while RNNoise reports speech and the denoised
  signal is above −50 dBFS. Otherwise it would raise background noise in pauses.
- Three profiles (natural, podcast, gaming) choose filter and compressor
  settings. Suppression, automatic gain and the whole chain can be switched off
  while running.
- Processing runs on the session thread, not in an audio callback.

## Evidence (2026-12-27)

Level change caused by the suppressor: speech 0.0 dB, room noise recorded by the
phone −25.1 dB, pink noise −27.9 dB, brown noise −48.2 dB, digital white noise
−3.3 dB.

## Consequences

- Full-band white noise is barely reduced; the model was not trained for it.
- Music and other non-speech sources are damaged. Disable the suppression for
  them.
