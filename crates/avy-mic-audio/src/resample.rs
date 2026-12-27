//! Streaming windowed-sinc resampler with a continuously adjustable rate.

use std::f64::consts::PI;

const PHASES: usize = 256;
const BASE_TAPS: usize = 32;
/// Passband share kept below the lower Nyquist frequency.
const ROLLOFF: f64 = 0.94;

/// Mono resampler for rate conversion and clock drift compensation.
#[derive(Debug, Clone)]
pub struct Resampler {
    /// `PHASES + 1` rows of `taps` coefficients.
    table: Vec<f32>,
    taps: usize,
    buffer: Vec<f32>,
    /// Position of the next output sample inside `buffer`.
    position: f64,
}

impl Resampler {
    /// Creates a resampler for rates around `input_per_output` input samples
    /// per output sample (for example 2.0 for 96 kHz to 48 kHz). Values that
    /// are not finite and positive are treated as 1.0.
    pub fn new(input_per_output: f64) -> Self {
        let step = if input_per_output.is_finite() && input_per_output > 0.0 {
            input_per_output
        } else {
            1.0
        };
        let scale = step.max(1.0);
        let taps = (BASE_TAPS as f64 * scale).ceil() as usize;
        let taps = taps + taps % 2;
        let half = (taps / 2) as f64;
        let cutoff = ROLLOFF / scale;
        let mut table = Vec::with_capacity((PHASES + 1) * taps);
        for phase in 0..=PHASES {
            let fraction = phase as f64 / PHASES as f64;
            let row: Vec<f64> = (0..taps)
                .map(|tap| {
                    let x = tap as f64 - (half - 1.0) - fraction;
                    let angle = PI * x * cutoff;
                    let sinc = if angle.abs() < 1e-9 {
                        1.0
                    } else {
                        angle.sin() / angle
                    };
                    let edge = (x / half).clamp(-1.0, 1.0);
                    // Blackman window.
                    let window = 0.42 + 0.5 * (PI * edge).cos() + 0.08 * (2.0 * PI * edge).cos();
                    sinc * window
                })
                .collect();
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|value| (value / sum) as f32));
        }
        Self {
            table,
            taps,
            buffer: vec![0.0; taps / 2 - 1],
            position: half - 1.0,
        }
    }

    /// Consumes `input` and appends the available output samples to `output`,
    /// advancing `step` input samples per output sample.
    pub fn process(&mut self, input: &[f32], step: f64, output: &mut Vec<f32>) {
        self.buffer.extend_from_slice(input);
        let half = self.taps / 2;
        while self.position as usize + half < self.buffer.len() {
            let index = self.position as usize;
            let phase = (self.position - index as f64) * PHASES as f64;
            let row = (phase as usize).min(PHASES - 1);
            let blend = (phase - row as f64) as f32;
            let samples = &self.buffer[index + 1 - half..index + 1 + half];
            let current = &self.table[row * self.taps..][..self.taps];
            let next = &self.table[(row + 1) * self.taps..][..self.taps];
            let value: f32 = samples
                .iter()
                .zip(current.iter().zip(next))
                .map(|(sample, (a, b))| sample * (a + (b - a) * blend))
                .sum();
            output.push(value);
            self.position += step;
        }
        let consumed = (self.position as usize + 1)
            .saturating_sub(half)
            .min(self.buffer.len());
        self.buffer.drain(..consumed);
        self.position -= consumed as f64;
    }
}

/// Converts a complete mono recording between sample rates.
pub fn resample(input: &[f32], from_hz: u32, to_hz: u32) -> Vec<f32> {
    if from_hz == to_hz || from_hz == 0 || to_hz == 0 {
        return input.to_vec();
    }
    let step = f64::from(from_hz) / f64::from(to_hz);
    let mut resampler = Resampler::new(step);
    let frames = (input.len() as f64 / step).round() as usize;
    let mut output = Vec::with_capacity(frames + 1);
    resampler.process(input, step, &mut output);
    let flush = vec![0.0; resampler.taps];
    resampler.process(&flush, step, &mut output);
    output.truncate(frames);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f64, rate: f64, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| (2.0 * PI * hz * n as f64 / rate).sin() as f32)
            .collect()
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn converts_common_rates_accurately() {
        for (from, to) in [(44_100, 48_000), (96_000, 48_000), (16_000, 48_000)] {
            let output = resample(&tone(1_000.0, f64::from(from), from as usize), from, to);
            assert_eq!(output.len(), to as usize);
            let expected = tone(1_000.0, f64::from(to), to as usize);
            let middle = 1_000..to as usize - 1_000;
            let error: Vec<f32> = output[middle.clone()]
                .iter()
                .zip(&expected[middle])
                .map(|(a, b)| a - b)
                .collect();
            assert!(rms(&error) < 1e-3, "{from}->{to}: {}", rms(&error));
        }
    }

    #[test]
    fn suppresses_aliases_when_downsampling() {
        let output = resample(&tone(30_000.0, 96_000.0, 96_000), 96_000, 48_000);
        assert!(rms(&output[1_000..47_000]) < 1e-3);
    }

    #[test]
    fn drift_compensation_changes_length_without_discontinuities() {
        let input = tone(440.0, 48_000.0, 48_000);
        let mut resampler = Resampler::new(1.0);
        let mut output = Vec::new();
        for (index, block) in input.chunks(480).enumerate() {
            let step = if index < 50 { 1.005 } else { 0.995 };
            resampler.process(block, step, &mut output);
        }
        assert!((47_950..48_050).contains(&output.len()), "{}", output.len());
        let steepest = output
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0, f32::max);
        // A 440 Hz unit sine changes by at most 0.058 per sample.
        assert!(steepest < 0.06, "{steepest}");
    }
}
