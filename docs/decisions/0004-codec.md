# ADR 0004: Audio codec and block format

- Status: Superseded by ADR 0010 (PCM16 remains as an option)
- Date: 2026-12-24

## Context

The stream carries the engine's fixed processing blocks from Android capture to
the Linux desktop. The codec choice must respect the 10 ms block size, keep
latency deterministic, be implementable in Rust and in the Android app with a
small dependency footprint, and support the MSRV 1.85 and no-`unsafe` rules.
The first proof of concept runs on a LAN/VPN link and prioritizes a correct,
verifiable end-to-end path over bandwidth efficiency.

## Options considered

1. **Opus.** Excellent compression and concealment at 16-48 kbps and 10 ms
   frames, but requires integrating an encoder/decoder (native `libopus` or
   Android `MediaCodec`) with NDK/JNI or additional Rust crates, and its
   variable bitrate and packet loss behavior would need quality and latency
   measurements before trusting it. Deferred until bandwidth, cellular or
   multi-stream requirements justify it.
2. **Raw PCM16 mono 48 kHz.** Uncompressed signed 16-bit little-endian samples in
   fixed 480-frame blocks. Native on Android (`AudioRecord` PCM16) and trivial
   to convert in Rust with no codec dependency. Bandwidth is higher (about
   795 kbps of protocol datagrams, or 768 kbps of PCM payload), acceptable for
   the LAN proof of concept.
3. **Raw float32 PCM.** Avoids quantization, but doubles payload size to 1920
   bytes per 10 ms block and still requires clipping/NaN handling at the network
   boundary because peers are untrusted. Rejected in favor of PCM16 for the
   wire format.

Option 2 was selected.

## Decision

- Protocol v1 audio payload is mono 48 kHz signed 16-bit little-endian PCM,
  codec identifier `0`, with exactly 480 frames (10 ms) per datagram. Samples
  are stored sample-by-sample as `i16` little-endian, 960 bytes per block.
- Rust converts `f32` samples with symmetric full-scale clamping:
  non-finite values become silence, finite values are clamped to `[-1.0, 1.0]`
  and scaled by 32768 with rounding, then clamped to `[-32768, 32767]`
  (`-1.0` maps to `-32768`, `1.0` maps to `32767`). Decoding divides by 32768.
  The Android client reads `AudioRecord` PCM16 directly and copies little-endian
  bytes into the payload.
- An audio datagram is an 18-byte header (magic, version, type, codec, reserved,
  big-endian 64-bit sequence, big-endian 16-bit payload length) plus the
  960-byte AES-256-GCM ciphertext and 16-byte authentication tag, totalling
  994 bytes. The payload length field is always 960; malformed headers are
  rejected before decryption.
- Protocol messages are fixed-size and bounded: malformed lengths, wrong
  codec, non-zero reserved fields, zero sequence numbers and bad magic/version
  are rejected without allocation proportional to attacker input.
- Sequence numbers start at 1 and increase by 1 per 10 ms block. Phases 3–4
  did not retransmit or conceal missing blocks. Phase 11 adds receive-side
  reordering, an adaptive jitter buffer and simple block-repeat PLC in ADR
  0008; FEC, Opus and other codec identifiers remain future work.
- There is no resampling in protocol v1: both endpoints must provide 48 kHz mono
  audio, matching the engine default.

## Consequences

- The first Android-to-desktop proof of concept has no codec dependency, is
  easy to interop-test across Rust and Kotlin/JCA, and preserves sample-exact
  behavior for representable values.
- Bandwidth is roughly 795 kbps at the protocol layer (768 kbps PCM plus 18
  bytes header and 16 bytes AEAD tag per 10 ms block), plus UDP/IP headers.
  This is acceptable on a LAN but excessive for cellular or many simultaneous
  streams; Opus or another compressed codec will be evaluated before WAN or
  multi-client use.
- 16-bit quantization limits dynamic range to about 96 dB and clips signals
  beyond full scale. Engine float blocks are clamped before encoding.
- No forward error correction and no Opus-grade packet loss concealment;
  Phase 11's simple repeated-block PLC and adaptive jitter buffer are specified
  in ADR 0008, while network jitter can still exceed the configured ring budget.
