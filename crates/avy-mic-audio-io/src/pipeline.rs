//! Allocation-free per-block processing shared by the capture and playback callbacks.
//!
//! The capture callback assembles incoming device frames into fixed-size mono
//! `f32` blocks, applies gain and full-scale clamping per block, and pushes each
//! completed block into the ring buffer. The playback callback drains ring buffer
//! frames into device channels. Neither path allocates, locks or blocks.

use cpal::{FromSample, Sample, SizedSample};
use crossbeam_queue::ArrayQueue;

/// Measurements collected during one capture callback.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct InputCallbackOutcome {
    /// Mono frames received from the device.
    pub captured_frames: u64,
    /// Fixed-size processing blocks completed by this callback.
    pub processed_blocks: u64,
    /// Frames pushed into the ring buffer from completed blocks.
    pub pushed_frames: u64,
    /// Frames dropped because the ring buffer was full.
    pub dropped_frames: u64,
    /// Frames containing non-finite samples, replaced with silence.
    pub invalid_frames: u64,
    /// Processed frames clamped to full scale.
    pub clipped_samples: u64,
    /// Largest absolute pre-gain mono sample value in the callback.
    pub peak: f32,
    /// Sum of squared pre-gain mono samples in the callback.
    pub sum_squares: f64,
}

/// Measurements collected while filling one playback callback block from mono `f32`.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct OutputCallbackOutcome {
    /// Output frames written, including underrun silence.
    pub frames: u64,
    /// Frames filled with buffered audio.
    pub played: u64,
    /// Frames filled with silence because the ring buffer was empty.
    pub underrun: u64,
    /// Largest absolute value of the played mono samples.
    pub peak: f32,
    /// Sum of squared played mono samples.
    pub sum_squares: f64,
}

/// Capture-side state that assembles device callbacks into fixed-size blocks.
///
/// Allocated once when the stream is built; methods called from the real-time
/// callback only write into the preallocated block buffer and the ring buffer.
pub(crate) struct CaptureProcessor {
    block: Vec<f32>,
    filled: usize,
    gain: f32,
}

impl CaptureProcessor {
    /// Creates the processor and its preallocated processing block.
    pub(crate) fn new(frames_per_block: u32, gain: f32) -> Self {
        Self {
            block: vec![0.0; frames_per_block as usize],
            filled: 0,
            gain,
        }
    }

    /// Downmixes `data` to mono, fills the current processing block and pushes
    /// every completed block into `producer` after applying gain and clamping.
    pub(crate) fn process<T>(
        &mut self,
        data: &[T],
        channels: usize,
        queue: &ArrayQueue<f32>,
        outcome: &mut InputCallbackOutcome,
    ) where
        T: SizedSample,
        f32: FromSample<T>,
    {
        if channels == 0 || self.block.is_empty() {
            return;
        }

        for frame in data.chunks_exact(channels) {
            let mut sum = 0.0_f32;
            for &sample in frame {
                sum += f32::from_sample(sample);
            }
            let mut mono = sum / channels as f32;
            if !mono.is_finite() {
                outcome.invalid_frames += 1;
                mono = 0.0;
            }

            outcome.captured_frames += 1;
            outcome.peak = outcome.peak.max(mono.abs());
            outcome.sum_squares += f64::from(mono) * f64::from(mono);
            self.block[self.filled] = mono;
            self.filled += 1;

            if self.filled == self.block.len() {
                self.flush_block(queue, outcome);
            }
        }
        // Trailing samples that do not form a complete frame are ignored; CPAL
        // blocks are frame-aligned.
    }

    fn flush_block(&mut self, queue: &ArrayQueue<f32>, outcome: &mut InputCallbackOutcome) {
        for sample in &mut self.block {
            *sample *= self.gain;
            if *sample > 1.0 || *sample < -1.0 {
                outcome.clipped_samples += 1;
                *sample = sample.clamp(-1.0, 1.0);
            } else if !sample.is_finite() {
                *sample = 0.0;
            }
        }

        let mut pushed = 0_u64;
        for sample in &self.block {
            if queue.push(*sample).is_err() {
                break;
            }
            pushed += 1;
        }
        let block_len = self.block.len() as u64;
        outcome.processed_blocks += 1;
        outcome.pushed_frames += pushed;
        outcome.dropped_frames += block_len - pushed;
        self.filled = 0;
    }
}

/// Pulls one mono frame per output frame from the ring buffer, duplicates the
/// result across all output channels and returns callback measurements.
pub(crate) fn process_output_block<T>(
    data: &mut [T],
    channels: usize,
    queue: &ArrayQueue<f32>,
    outcome: &mut OutputCallbackOutcome,
) where
    T: SizedSample + FromSample<f32>,
{
    if channels == 0 {
        return;
    }

    for frame in data.chunks_exact_mut(channels) {
        let value = match queue.pop() {
            Some(sample) => {
                outcome.played += 1;
                if sample.is_finite() {
                    sample.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            }
            None => {
                outcome.underrun += 1;
                0.0
            }
        };

        outcome.frames += 1;
        outcome.peak = outcome.peak.max(value.abs());
        outcome.sum_squares += f64::from(value) * f64::from(value);
        frame.fill(T::from_sample(value));
    }

    let remainder = data.len() % channels;
    if remainder > 0 {
        let start = data.len() - remainder;
        data[start..].fill(T::EQUILIBRIUM);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f32, expected: f32) -> bool {
        (actual - expected).abs() < 1e-6
    }

    #[test]
    fn capture_downmixes_stereo_to_mono_and_assembles_blocks() {
        let queue = ArrayQueue::<f32>::new(16);
        let mut processor = CaptureProcessor::new(2, 1.0);
        let mut outcome = InputCallbackOutcome::default();
        // Six mono frames as stereo: averages are 0.5, -1.0, 0.5, 0, 0.25, -0.25.
        let first = [1.0_f32, 0.0, -1.0, -1.0, 0.25, 0.75];
        let second = [0.0_f32, 0.0, 1.0, -0.5];

        processor.process(&first, 2, &queue, &mut outcome);
        assert_eq!(queue.len(), 2);
        assert_eq!(outcome.processed_blocks, 1);
        assert_eq!(outcome.captured_frames, 3);
        assert!(approx(outcome.peak, 1.0));
        assert!(approx(outcome.sum_squares as f32, 1.5));

        processor.process(&second, 2, &queue, &mut outcome);
        assert_eq!(outcome.processed_blocks, 2);
        assert_eq!(outcome.captured_frames, 5);
        assert_eq!(queue.len(), 4);

        assert!(approx(queue.pop().unwrap(), 0.5));
        assert!(approx(queue.pop().unwrap(), -1.0));
        assert!(approx(queue.pop().unwrap(), 0.5));
        assert!(approx(queue.pop().unwrap(), 0.0));
    }

    #[test]
    fn capture_holds_partial_block_until_next_callback() {
        let queue = ArrayQueue::<f32>::new(8);
        let mut processor = CaptureProcessor::new(4, 1.0);
        let mut outcome = InputCallbackOutcome::default();

        processor.process(&[0.1_f32, 0.2], 1, &queue, &mut outcome);
        assert_eq!(outcome.processed_blocks, 0);
        assert_eq!(outcome.pushed_frames, 0);
        assert_eq!(queue.len(), 0);

        processor.process(&[0.3_f32, 0.4], 1, &queue, &mut outcome);
        assert_eq!(outcome.processed_blocks, 1);
        assert_eq!(outcome.pushed_frames, 4);
        assert_eq!(queue.len(), 4);
        assert!(approx(queue.pop().unwrap(), 0.1));
    }

    #[test]
    fn capture_counts_overruns_invalid_and_clipping() {
        let queue = ArrayQueue::<f32>::new(2);
        let mut processor = CaptureProcessor::new(4, 2.0);
        let mut outcome = InputCallbackOutcome::default();
        let input = [0.5_f32, f32::NAN, 0.6, -0.75];

        processor.process(&input, 1, &queue, &mut outcome);

        assert_eq!(outcome.captured_frames, 4);
        assert_eq!(outcome.invalid_frames, 1);
        assert_eq!(outcome.processed_blocks, 1);
        // Gain 2.0 keeps 0.5 at full scale, clamps 0.6 and -0.75, and replaces NaN with 0.
        assert_eq!(outcome.clipped_samples, 2);
        assert_eq!(outcome.pushed_frames, 2);
        assert_eq!(outcome.dropped_frames, 2);
        assert!(approx(outcome.peak, 0.75));
        assert_eq!(queue.len(), 2);
        assert!(approx(queue.pop().unwrap(), 1.0));
        assert!(approx(queue.pop().unwrap(), 0.0));
    }

    #[test]
    fn capture_converts_integer_samples() {
        let queue = ArrayQueue::<f32>::new(4);
        let mut processor = CaptureProcessor::new(2, 1.0);
        let mut outcome = InputCallbackOutcome::default();
        // Mid-scale i16 samples on both channels average to +0.5, full-scale to -1.0.
        let input = [16_384_i16, 16_384, -32_768, -32_768];

        processor.process(&input, 2, &queue, &mut outcome);

        assert_eq!(outcome.processed_blocks, 1);
        assert!(approx(queue.pop().unwrap(), 0.5));
        assert!(approx(queue.pop().unwrap(), -1.0));
    }

    #[test]
    fn playback_duplicates_mono_and_counts_underrun() {
        let queue = ArrayQueue::<f32>::new(4);
        queue.push(0.25).unwrap();
        queue.push(-0.5).unwrap();
        let mut output = [0.0_f32; 6];
        let mut outcome = OutputCallbackOutcome::default();

        process_output_block(&mut output, 2, &queue, &mut outcome);

        assert_eq!(outcome.frames, 3);
        assert_eq!(outcome.played, 2);
        assert_eq!(outcome.underrun, 1);
        assert!(approx(outcome.peak, 0.5));
        assert!(approx(outcome.sum_squares as f32, 0.3125));
        assert_eq!(output, [0.25, 0.25, -0.5, -0.5, 0.0, 0.0]);
    }

    #[test]
    fn playback_converts_to_integer_output() {
        let queue = ArrayQueue::<f32>::new(4);
        for sample in [0.5_f32, -1.0, 1.0] {
            queue.push(sample).unwrap();
        }
        let mut output = [0_i16; 6];
        let mut outcome = OutputCallbackOutcome::default();

        process_output_block(&mut output, 2, &queue, &mut outcome);

        assert_eq!(outcome.frames, 3);
        assert_eq!(outcome.underrun, 0);
        let half = i16::from_sample(0.5_f32);
        let minimum = i16::from_sample(-1.0_f32);
        let maximum = i16::from_sample(1.0_f32);
        assert_eq!(output, [half, half, minimum, minimum, maximum, maximum]);
    }

    #[test]
    fn zero_channel_blocks_are_ignored() {
        let queue = ArrayQueue::<f32>::new(4);
        let mut processor = CaptureProcessor::new(4, 1.0);
        let mut input = InputCallbackOutcome::default();
        let mut output = [0.0_f32; 4];
        let mut playback = OutputCallbackOutcome::default();

        processor.process(&[1.0_f32, 2.0], 0, &queue, &mut input);
        process_output_block(&mut output, 0, &queue, &mut playback);

        assert_eq!(input, InputCallbackOutcome::default());
        assert_eq!(playback, OutputCallbackOutcome::default());
        assert_eq!(queue.len(), 0);
        assert_eq!(output, [0.0; 4]);
    }
}
