# ADR 0008: Adaptive jitter buffer and packet loss concealment

- Status: Accepted
- Date: 2026-12-26

## Context

Protocol v1 delivers authenticated 10 ms PCM16 blocks over UDP. Phase 3 left
arrival jitter, out-of-order packets and packet loss to the clock domain of the
playback ring: the previous frame queue appended every authenticated block in
arrival order, had no concealment and could overflow the 8-block playback ring
when a burst arrived. The Android emulator run recorded 640 dropped frames in
a 9 s session, and the roadmap listed the missing jitter buffer and packet loss
concealment as a top risk. A new transport optimization must preserve the wire
protocol and Android interoperability, add no audio-callback allocation,
locking or I/O, avoid `unsafe` and keep the dependency set small.

## Options considered

1. **Enlarge the fixed playback ring.** Simple, but adds permanent latency for
   every network and still drops burst audio once the fixed ring fills. It
   cannot reorder blocks or conceal a missing sequence.
2. **Adopt WebRTC/Opus jitter buffering and concealment.** Provides mature
   adaptive playout and codec-level concealment, but requires a large native
   dependency tree, an Opus protocol revision and matching Android work. It is
   disproportionate for the LAN proof of concept and would delay a
   protocol-compatible improvement.
3. **Purpose-built block jitter buffer in `avy-mic-stream` with output
   backpressure.** Keep the PCM16 wire format unchanged, reorder authenticated
   blocks by sequence, adapt a target depth from arrival jitter, conceal short
   losses with a bounded fade and only move blocks into playback rings when all
   active outputs have room. This stays pure Rust and reuses the existing
   bounded `ArrayQueue` playback path.

Option 3 was selected.

## Decision

- `avy-mic-stream::JitterBuffer` is a bounded, sequence-ordered reorder buffer
  for decrypted blocks. The constructor takes the minimum and maximum target
  depth in blocks; the host passes `prefill_blocks` and `ring_blocks - 1`.
- Arrival jitter is estimated with an RFC 3550-style EWMA of the absolute
  deviation between observed and expected inter-arrival time (`alpha = 1/16`).
  The adaptive target is
  `clamp(min_target + round(2 * jitter / block_duration), min_target, max_target)`.
  The minimum is the configured playback prefill; the maximum leaves one block
  of headroom below the configured ring capacity. Sustained jitter is required
  to raise the target; steady arrivals decay it back to the minimum.
- The reorder queue is bounded to `max(32, 2 * max_target)` blocks. Late,
  duplicate and overflowing blocks are counted and discarded without
  affecting playback of buffered sequences.
- `StreamReceiver::lost_packets` maintains a 64-entry received-sequence mask
  relative to the highest accepted sequence. Gaps inferred when a higher
  sequence arrives early are cleared when the late block is authenticated, so
  reordering is not reported as loss; `JitterStats` remains the effective
  playout loss/concealment view.
- Missing sequences produce at most three consecutive concealment blocks by
  repeating the last real block with `0.5^n` attenuation (`n = 1..=3`). After
  three concealed blocks the expected sequence skips to the earliest available
  block. If the playback ring drained to silence before new audio arrives,
  `observe_playback_underrun` records one episode and the next block resyncs
  without concealing the outage gap. A new authenticated handshake calls
  `JitterBuffer::reset`, clearing buffered and playout state while preserving
  cumulative diagnostics counters.
- `ReceiveSession::step` feeds the jitter buffer with session-relative arrival
  timestamps, resets it when `StreamReceiver` accepts a new handshake, and
  fills the playback rings only while every active producer has room for a
  full block within the current target depth
  (`queued_frames + frames_per_block <= target_blocks * frames_per_block`).
  This prevents partial-block pushes and ring overflow during network bursts.
  If no blocks are buffered and all output rings are empty, the session records
  a playback underrun episode once.
- Diagnostics are exposed as `JitterStats` in `SessionSnapshot`, the CLI
  `receive` stats line (`jb[buf=... target=... arrival_jitter=...ms reordered=...
  dropped=... plc=... skipped=... underruns=...]`), the desktop `SnapshotDto`
  (camelCase JSON) and the desktop Diagnostics panel.
- `avy-mic-stream` no longer depends on `crossbeam-queue`; the playback rings in
  `avy-mic-audio-io` still use it. The wire protocol, codec byte, packet sizes
  and Android client are unchanged.

## Consequences

- Network bursts are absorbed by the bounded reorder buffer and adaptive target
  instead of overflowing the playback ring; normal host operation pushes whole
  blocks only when every active output has room.
- Out-of-order authenticated blocks are replayed in sequence order, and short
  losses no longer create hard 10 ms skips. Concealment is deliberately simple
  (repeated, attenuated audio), not Opus-grade PLC, and there is still no FEC
  or retransmission.
- The jitter buffer runs only on the non-real-time session thread; audio
  callbacks remain unchanged and lock-free. The reorder `VecDeque` may allocate
  on the session thread but not in an audio callback.
- The effective latency budget is bounded by the configured ring capacity
  (`ring_blocks - 1` blocks); a small ring limits jitter adaptation. Adaptive
  target growth can be observed through the new diagnostics.
- Real Wi-Fi/LAN loss and jitter on a physical Android device remain
  unvalidated; Phase 11 evidence covers deterministic unit tests, raw UDP
  reordering/loss loopback tests and real-audio desktop E2E tests under
  injected reorder/loss. Opus, FEC, forward secrecy/rekeying and handshake
  rate limiting remain future work.

## 2026-12-27 update: sizing, recovery and clock drift

Measurements with a physical phone showed that the design above did not hold on
real Wi-Fi: latency climbed to 310 ms and never recovered, and every session
refresh emptied the buffer. Replaced behavior:

- The buffer stores encoded packets, so a lost block can be recovered from the
  FEC data of its successor (ADR 0010).
- The target depth is the 97th percentile of the arrival delay spread over the
  last 5 s plus what the output device needs. An average of jitter reacts too
  late to the bursts that Wi-Fi power saving produces.
- Playout starts, and resumes after an interruption, only with the full target
  buffered. Packets beyond it are discarded at that moment.
- Excess latency is removed by dropping blocks that are silent after noise
  suppression and by playing up to 0.5 % faster. The same rate control absorbs
  the clock drift between phone and sound card, using a windowed-sinc resampler
  in `avy-mic-audio`.
- The device queue holds one callback plus one to two blocks; everything else
  waits in the jitter buffer.
