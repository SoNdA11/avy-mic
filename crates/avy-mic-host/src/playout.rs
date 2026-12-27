//! Output device feeding with latency control.

use std::collections::VecDeque;

use avy_mic_audio::Resampler;
use avy_mic_audio_io::{PlaybackProducer, PlaybackSession};
use avy_mic_protocol::FRAMES_PER_BLOCK;

const BLOCK: f64 = FRAMES_PER_BLOCK as f64;
/// Depth observations considered (about one second).
const WINDOW: usize = 100;
/// Depth deviation in blocks that is tolerated without correction.
const TOLERANCE: f64 = 1.0;
/// Rate change per block of deviation, and its inaudible limit.
const GAIN: f64 = 0.002;
const MAX_CORRECTION: f64 = 0.005;

/// Derives a playback rate that keeps the buffered audio near its target.
///
/// The sender, the virtual microphone and the speakers all run on different
/// clocks. Without correction their drift would slowly fill or empty the
/// buffers and eventually cause audible gaps.
#[derive(Debug, Default)]
pub(crate) struct RateControl {
    depths: VecDeque<f64>,
}

impl RateControl {
    /// Records the current depth and returns how many blocks the peak depth
    /// of the last second exceeds `desired`.
    ///
    /// The peak corresponds to packets that arrived without network delay, so
    /// it measures buffering latency independently of jitter.
    pub(crate) fn observe(&mut self, depth: f64, desired: f64) -> f64 {
        if self.depths.len() == WINDOW {
            self.depths.pop_front();
        }
        self.depths.push_back(depth);
        if self.depths.len() < WINDOW {
            return 0.0;
        }
        self.depths.iter().copied().fold(f64::MIN, f64::max) - desired
    }

    /// Input samples to consume per output sample for a given excess.
    pub(crate) fn step(excess: f64) -> f64 {
        if excess.abs() <= TOLERANCE {
            return 1.0;
        }
        1.0 + (excess * GAIN).clamp(-MAX_CORRECTION, MAX_CORRECTION)
    }

    /// Accounts for `blocks` that were removed without being played.
    pub(crate) fn discarded(&mut self, blocks: f64) {
        for depth in &mut self.depths {
            *depth -= blocks;
        }
    }

    /// Forgets measurements after the depth changed abruptly.
    pub(crate) fn restart(&mut self) {
        self.depths.clear();
    }
}

/// One playback device together with its rate compensation.
pub(crate) struct Output {
    pub(crate) session: PlaybackSession,
    producer: PlaybackProducer,
    resampler: Resampler,
    control: RateControl,
    scratch: Vec<f32>,
}

impl Output {
    pub(crate) fn new(session: PlaybackSession) -> Self {
        let producer = session.producer();
        Self {
            session,
            producer,
            resampler: Resampler::new(1.0),
            control: RateControl::default(),
            scratch: Vec::with_capacity(FRAMES_PER_BLOCK * 2),
        }
    }

    /// Audio queued for the device, in blocks.
    pub(crate) fn depth(&self) -> f64 {
        self.producer.queued_frames() as f64 / BLOCK
    }

    /// Blocks requested by one device callback.
    pub(crate) fn callback_depth(&self) -> f64 {
        f64::from(self.session.snapshot().output.block_frames_max) / BLOCK
    }

    /// Blocks to keep queued: one callback, one block of margin for a late
    /// session poll and the block that is being consumed.
    pub(crate) fn required_depth(&self) -> f64 {
        self.callback_depth() + 2.0
    }

    /// Queues a block at the given playback rate.
    pub(crate) fn push(&mut self, block: &[f32; FRAMES_PER_BLOCK], step: f64) {
        self.scratch.clear();
        self.resampler.process(block, step, &mut self.scratch);
        self.producer.push_block(&self.scratch);
    }

    /// Queues a block on an output that does not pace the session, following
    /// its own clock.
    pub(crate) fn push_following(&mut self, block: &[f32; FRAMES_PER_BLOCK]) {
        let required = self.required_depth();
        let depth = self.depth();
        if depth == 0.0 {
            // Rebuild the cushion after start or an interruption.
            self.control.restart();
            for _ in 1..required.ceil() as usize {
                self.producer.push_block(&[0.0; FRAMES_PER_BLOCK]);
            }
        } else if depth > required + 4.0 {
            self.control.restart();
            return;
        }
        let excess = self.control.observe(self.depth(), required);
        self.push(block, RateControl::step(excess));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_is_neutral_near_target_and_bounded_elsewhere() {
        assert_eq!(RateControl::step(0.9), 1.0);
        assert!(RateControl::step(1.5) > 1.0);
        assert_eq!(RateControl::step(50.0), 1.0 + MAX_CORRECTION);
        assert_eq!(RateControl::step(-50.0), 1.0 - MAX_CORRECTION);
    }

    /// Simulates 10 minutes with a sender clock 200 ppm off.
    #[test]
    fn clock_drift_is_absorbed_without_underrun_or_latency_growth() {
        for drift in [1.0002, 0.9998] {
            let mut control = RateControl::default();
            let (desired, mut depth) = (4.0, 4.0);
            for block in 0..60_000 {
                let excess = control.observe(depth, desired);
                let step = RateControl::step(excess);
                // One block is consumed from the sender's clock while the
                // device plays `1 / step` blocks of it.
                depth += drift - step;
                assert!((1.5..6.5).contains(&depth), "block {block}: {depth}");
            }
        }
    }
}
