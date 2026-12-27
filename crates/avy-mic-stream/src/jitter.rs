//! Adaptive jitter buffer for still-encoded audio packets.
//!
//! Packets stay encoded until playout so the decoder can recover a lost block
//! from the forward error correction data of its successor.

use std::collections::VecDeque;
use std::time::Duration;

use avy_mic_protocol::{FRAMES_PER_BLOCK, SAMPLE_RATE_HZ};

use crate::receiver::AudioPacket;

const BLOCK_MICROS: i64 = FRAMES_PER_BLOCK as i64 * 1_000_000 / SAMPLE_RATE_HZ as i64;
/// Arrival history used to size the buffer (5 s of audio).
const DELAY_WINDOW: usize = 500;
/// Share of packets, in percent, that must arrive within the target depth.
const DELAY_PERCENTILE: usize = 97;
/// Longest gap that is concealed block by block before skipping ahead.
const MAX_CONSECUTIVE_CONCEAL: u32 = 3;
/// Packets queued beyond the maximum target before the oldest is discarded.
const OVERFLOW_MARGIN: usize = 32;

/// Instruction for the next playout block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Playout {
    /// Decode and play this packet.
    Packet(AudioPacket),
    /// The next block was lost. `next` is its successor when already buffered,
    /// usable for forward error correction; it is delivered again later.
    Lost {
        /// Packet that immediately follows the lost one.
        next: Option<AudioPacket>,
    },
    /// Nothing arrived in time; bridge the gap without consuming a sequence.
    Stretch,
}

/// Cumulative diagnostics of a [`JitterBuffer`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct JitterStats {
    /// Packets currently waiting for playout.
    pub buffered_blocks: u32,
    /// Current adaptive target depth in blocks.
    pub target_blocks: u32,
    /// Observed arrival delay spread in microseconds.
    pub arrival_jitter_us: u64,
    /// Packets accepted after a later sequence had already arrived.
    pub reordered_blocks: u64,
    /// Packets discarded as late, duplicate or overflowing.
    pub dropped_blocks: u64,
    /// Blocks synthesized for lost or late packets.
    pub concealed_blocks: u64,
    /// Lost blocks for which the successor was available for recovery.
    pub recoverable_blocks: u64,
    /// Lost sequences skipped after a long gap.
    pub skipped_blocks: u64,
    /// Packets discarded to return to the target latency after an outage.
    pub trimmed_blocks: u64,
    /// Playout interruptions that required rebuffering.
    pub underruns: u64,
}

/// Reorders packets and decides when each block is played.
///
/// The target depth follows the spread of recent arrival delays. Playout only
/// starts, or resumes after an interruption, once that depth is available;
/// packets that queued up beyond it during an outage are discarded so latency
/// never accumulates.
#[derive(Debug)]
pub struct JitterBuffer {
    packets: VecDeque<AudioPacket>,
    delays: VecDeque<i64>,
    min_target: usize,
    max_target: usize,
    target: usize,
    spread_us: i64,
    next_sequence: Option<u64>,
    buffering: bool,
    consecutive_concealed: u32,
    stats: JitterStats,
}

impl JitterBuffer {
    /// Creates an empty buffer.
    ///
    /// `min_target_blocks` is the depth the output needs on a perfect network;
    /// the measured delay spread is added on top, up to `max_target_blocks`.
    pub fn new(min_target_blocks: u32, max_target_blocks: u32) -> Self {
        let min_target = (min_target_blocks as usize).max(1);
        let max_target = (max_target_blocks as usize).max(min_target);
        Self {
            packets: VecDeque::new(),
            delays: VecDeque::with_capacity(DELAY_WINDOW),
            min_target,
            max_target,
            target: min_target,
            spread_us: 0,
            next_sequence: None,
            buffering: true,
            consecutive_concealed: 0,
            stats: JitterStats::default(),
        }
    }

    /// Queues a packet that arrived at `arrived_at` on a monotonic clock.
    pub fn push(&mut self, packet: AudioPacket, arrived_at: Duration) {
        self.observe_arrival(packet.sequence, arrived_at);
        if self
            .next_sequence
            .is_some_and(|next| packet.sequence < next)
        {
            self.stats.dropped_blocks += 1;
            return;
        }
        match self
            .packets
            .binary_search_by_key(&packet.sequence, |queued| queued.sequence)
        {
            Ok(_) => {
                self.stats.dropped_blocks += 1;
                return;
            }
            Err(index) => {
                if index < self.packets.len() {
                    self.stats.reordered_blocks += 1;
                }
                self.packets.insert(index, packet);
            }
        }
        if self.packets.len() > self.max_target + OVERFLOW_MARGIN {
            self.packets.pop_front();
            self.stats.dropped_blocks += 1;
            self.next_sequence = self.packets.front().map(|packet| packet.sequence);
        }
    }

    /// Returns the next playout step, or `None` while (re)buffering or when no
    /// packet is available yet.
    pub fn pop(&mut self) -> Option<Playout> {
        if self.buffering {
            if self.packets.len() < self.target {
                return None;
            }
            while self.packets.len() > self.target {
                self.packets.pop_front();
                self.stats.trimmed_blocks += 1;
            }
            self.buffering = false;
            self.next_sequence = None;
        }
        let front = self.packets.front()?.sequence;
        let expected = self.next_sequence.unwrap_or(front);
        if front > expected && self.consecutive_concealed < MAX_CONSECUTIVE_CONCEAL {
            self.conceal();
            self.next_sequence = Some(expected + 1);
            let next = (front == expected + 1)
                .then(|| self.packets.front().cloned())
                .flatten();
            if next.is_some() {
                self.stats.recoverable_blocks += 1;
            }
            return Some(Playout::Lost { next });
        }
        self.stats.skipped_blocks += front - expected;
        self.consecutive_concealed = 0;
        self.next_sequence = Some(front + 1);
        self.packets.pop_front().map(Playout::Packet)
    }

    /// Bridges a moment in which the output is about to run dry although
    /// [`Self::pop`] has nothing to play.
    ///
    /// Returns `None` once the gap is too long to conceal; playout then waits
    /// until the target depth is buffered again.
    pub fn stretch(&mut self) -> Option<Playout> {
        if self.buffering || !self.packets.is_empty() {
            return None;
        }
        if self.consecutive_concealed < MAX_CONSECUTIVE_CONCEAL {
            self.conceal();
            return Some(Playout::Stretch);
        }
        self.buffering = true;
        self.consecutive_concealed = 0;
        self.stats.underruns += 1;
        None
    }

    /// Raises or lowers the depth required by the output device.
    pub fn set_min_target(&mut self, blocks: usize) {
        let spread = self.target - self.min_target.min(self.target);
        self.min_target = blocks.clamp(1, self.max_target);
        self.target = (self.min_target + spread).min(self.max_target);
    }

    /// Current target depth in blocks.
    pub fn target_blocks(&self) -> usize {
        self.target
    }

    /// Packets waiting for playout.
    pub fn len(&self) -> usize {
        self.packets.len()
    }

    /// Whether no packet is waiting for playout.
    pub fn is_empty(&self) -> bool {
        self.packets.is_empty()
    }

    /// Prepares for an unrelated stream while keeping cumulative counters.
    pub fn reset(&mut self) {
        let stats = self.stats;
        *self = Self::new(self.min_target as u32, self.max_target as u32);
        self.stats = stats;
    }

    /// Returns a copy of the diagnostics.
    pub fn stats(&self) -> JitterStats {
        JitterStats {
            buffered_blocks: self.packets.len() as u32,
            target_blocks: self.target as u32,
            arrival_jitter_us: self.spread_us.unsigned_abs(),
            ..self.stats
        }
    }

    fn conceal(&mut self) {
        self.consecutive_concealed += 1;
        self.stats.concealed_blocks += 1;
    }

    /// Tracks each packet's delay relative to an ideal 10 ms cadence. Only
    /// differences between delays matter, so the clocks need no common origin.
    fn observe_arrival(&mut self, sequence: u64, arrived_at: Duration) {
        let arrival = i64::try_from(arrived_at.as_micros()).unwrap_or(i64::MAX);
        let ideal = i64::try_from(sequence)
            .unwrap_or(i64::MAX)
            .saturating_mul(BLOCK_MICROS);
        if self.delays.len() == DELAY_WINDOW {
            self.delays.pop_front();
        }
        self.delays.push_back(arrival.saturating_sub(ideal));

        let mut sorted: Vec<i64> = self.delays.iter().copied().collect();
        let index = (sorted.len() - 1) * DELAY_PERCENTILE / 100;
        let (_, &mut late, _) = sorted.select_nth_unstable(index);
        let fastest = self.delays.iter().copied().min().unwrap_or(late);
        self.spread_us = late.saturating_sub(fastest);
        let blocks = usize::try_from((self.spread_us + BLOCK_MICROS - 1) / BLOCK_MICROS)
            .unwrap_or(self.max_target);
        self.target = (self.min_target + blocks).min(self.max_target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(sequence: u64) -> AudioPacket {
        AudioPacket {
            sequence,
            codec: 0,
            payload: vec![sequence as u8],
        }
    }

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    fn filled(sequences: &[u64]) -> JitterBuffer {
        let mut buffer = JitterBuffer::new(1, 16);
        for &sequence in sequences {
            buffer.push(packet(sequence), ms(sequence * 10));
        }
        // Fixes the starting point so tests control the whole sequence.
        buffer.buffering = false;
        buffer.next_sequence = Some(1);
        buffer
    }

    fn played(buffer: &mut JitterBuffer) -> Vec<String> {
        std::iter::from_fn(|| buffer.pop())
            .map(|step| match step {
                Playout::Packet(packet) => packet.sequence.to_string(),
                Playout::Lost { next: Some(next) } => format!("fec{}", next.sequence),
                Playout::Lost { next: None } => "plc".to_owned(),
                Playout::Stretch => "stretch".to_owned(),
            })
            .collect()
    }

    #[test]
    fn reorders_and_drops_late_and_duplicate_packets() {
        let mut buffer = filled(&[1, 3, 2, 3]);
        assert_eq!(played(&mut buffer), ["1", "2", "3"]);
        buffer.push(packet(2), ms(40));
        let stats = buffer.stats();
        assert_eq!(stats.reordered_blocks, 1);
        assert_eq!(stats.dropped_blocks, 2);
        assert_eq!(stats.concealed_blocks, 0);
    }

    #[test]
    fn lost_blocks_expose_their_successor_for_recovery() {
        let mut buffer = filled(&[1, 3, 6]);
        assert_eq!(played(&mut buffer), ["1", "fec3", "3", "plc", "fec6", "6"]);
        let stats = buffer.stats();
        assert_eq!(stats.concealed_blocks, 3);
        assert_eq!(stats.recoverable_blocks, 2);
        assert_eq!(stats.skipped_blocks, 0);
    }

    #[test]
    fn long_gaps_are_skipped_after_bounded_concealment() {
        let mut buffer = filled(&[1, 10]);
        assert_eq!(played(&mut buffer), ["1", "plc", "plc", "plc", "10"]);
        assert_eq!(buffer.stats().skipped_blocks, 5);
    }

    #[test]
    fn steady_arrivals_keep_minimum_target_and_spikes_raise_it() {
        let mut buffer = JitterBuffer::new(1, 8);
        for sequence in 1..=200 {
            buffer.push(packet(sequence), ms(sequence * 10));
            buffer.pop();
        }
        assert_eq!(buffer.target_blocks(), 1);
        for sequence in 201..=400 {
            let delay = if sequence % 10 == 0 { 35 } else { 0 };
            buffer.push(packet(sequence), ms(sequence * 10 + delay));
            buffer.pop();
        }
        assert_eq!(buffer.target_blocks(), 5);
        for sequence in 401..=600 {
            buffer.push(packet(sequence), ms(sequence * 10 + (sequence % 2) * 500));
        }
        assert_eq!(buffer.target_blocks(), 8, "target is bounded");
    }

    #[test]
    fn target_recovers_when_the_network_calms_down() {
        let mut buffer = JitterBuffer::new(1, 16);
        for sequence in 1..=1_200 {
            let delay = if sequence < 500 {
                (sequence % 8) * 10
            } else {
                0
            };
            buffer.push(packet(sequence), ms(sequence * 10 + delay));
            buffer.pop();
        }
        assert_eq!(buffer.target_blocks(), 1);
    }

    #[test]
    fn resumes_at_target_depth_without_accumulating_latency() {
        let mut buffer = filled(&[1]);
        assert_eq!(played(&mut buffer), ["1"]);
        for _ in 0..MAX_CONSECUTIVE_CONCEAL {
            assert_eq!(buffer.stretch(), Some(Playout::Stretch));
        }
        assert_eq!(buffer.stretch(), None);
        assert_eq!(buffer.stretch(), None);
        assert_eq!(buffer.stats().underruns, 1);

        // A 200 ms outage ends with every queued packet arriving at once.
        for sequence in 2..=21 {
            buffer.push(packet(sequence), ms(210));
        }
        let target = buffer.target_blocks();
        assert!(matches!(buffer.pop(), Some(Playout::Packet(_))));
        assert_eq!(buffer.len(), target - 1);
        assert_eq!(buffer.stats().trimmed_blocks as usize, 20 - target);
    }

    #[test]
    fn stretch_does_not_consume_sequences() {
        let mut buffer = filled(&[1]);
        buffer.pop();
        assert_eq!(buffer.stretch(), Some(Playout::Stretch));
        buffer.push(packet(2), ms(40));
        assert_eq!(buffer.stretch(), None);
        assert_eq!(played(&mut buffer), ["2"]);
        assert_eq!(buffer.stats().skipped_blocks, 0);
    }

    #[test]
    fn overflow_discards_oldest_and_reset_keeps_counters() {
        let mut buffer = JitterBuffer::new(1, 2);
        for sequence in 1..=40 {
            buffer.push(packet(sequence), ms(sequence * 10));
        }
        assert_eq!(buffer.len(), 2 + OVERFLOW_MARGIN);
        assert_eq!(buffer.stats().dropped_blocks, 6);
        buffer.reset();
        assert!(buffer.is_empty());
        assert_eq!(buffer.stats().dropped_blocks, 6);
        buffer.push(packet(1), ms(1_000));
        assert_eq!(played(&mut buffer), ["1"]);
    }
}
