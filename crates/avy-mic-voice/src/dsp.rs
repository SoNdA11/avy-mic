//! Sample-level processors for mono 48 kHz voice.

const SAMPLE_RATE: f32 = 48_000.0;
const SILENCE_DB: f32 = -120.0;

pub(crate) fn db_to_linear(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

pub(crate) fn linear_to_db(value: f32) -> f32 {
    if value > 1e-6 {
        20.0 * value.log10()
    } else {
        SILENCE_DB
    }
}

/// Per-sample smoothing coefficient for a time constant in milliseconds.
fn smoothing(time_ms: f32) -> f32 {
    (-1.0 / (time_ms * 0.001 * SAMPLE_RATE)).exp()
}

/// Second-order Butterworth high-pass filter against rumble and plosives.
#[derive(Debug, Clone)]
pub(crate) struct HighPass {
    b0: f32,
    b1: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl HighPass {
    pub(crate) fn new(cutoff_hz: f32) -> Self {
        let omega = std::f32::consts::TAU * cutoff_hz / SAMPLE_RATE;
        let (sin, cos) = omega.sin_cos();
        let alpha = sin * std::f32::consts::FRAC_1_SQRT_2;
        let a0 = 1.0 + alpha;
        Self {
            b0: (1.0 + cos) / 2.0 / a0,
            b1: -(1.0 + cos) / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    pub(crate) fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b0 * x - self.a2 * y;
        y
    }
}

/// Feed-forward compressor with a smoothed level detector.
#[derive(Debug, Clone)]
pub(crate) struct Compressor {
    threshold_db: f32,
    slope: f32,
    makeup: f32,
    attack: f32,
    release: f32,
    envelope: f32,
}

impl Compressor {
    pub(crate) fn new(threshold_db: f32, ratio: f32, makeup_db: f32) -> Self {
        Self {
            threshold_db,
            slope: 1.0 / ratio - 1.0,
            makeup: db_to_linear(makeup_db),
            attack: smoothing(5.0),
            release: smoothing(120.0),
            envelope: 0.0,
        }
    }

    pub(crate) fn process(&mut self, x: f32) -> f32 {
        let level = x.abs();
        let coefficient = if level > self.envelope {
            self.attack
        } else {
            self.release
        };
        self.envelope = level + coefficient * (self.envelope - level);
        let over = linear_to_db(self.envelope) - self.threshold_db;
        let gain = if over > 0.0 {
            db_to_linear(over * self.slope)
        } else {
            1.0
        };
        x * gain * self.makeup
    }
}

/// Peak limiter with instant attack, so the ceiling is never exceeded.
#[derive(Debug, Clone)]
pub(crate) struct Limiter {
    ceiling: f32,
    release: f32,
    gain: f32,
}

impl Limiter {
    pub(crate) fn new(ceiling_db: f32) -> Self {
        Self {
            ceiling: db_to_linear(ceiling_db),
            release: smoothing(80.0),
            gain: 1.0,
        }
    }

    pub(crate) fn process(&mut self, x: f32) -> f32 {
        let needed = self.ceiling / x.abs().max(self.ceiling);
        self.gain = needed.min(1.0 + self.release * (self.gain - 1.0));
        x * self.gain
    }
}

/// Slow automatic gain that levels speech and ignores pauses.
#[derive(Debug, Clone)]
pub(crate) struct AutoGain {
    gain_db: f32,
    applied: f32,
}

impl AutoGain {
    const TARGET_DB: f32 = -20.0;
    const RANGE_DB: std::ops::RangeInclusive<f32> = -12.0..=24.0;
    const SPEECH_PROBABILITY: f32 = 0.85;
    /// Level the denoised speech needs; residual noise stays below it.
    const SPEECH_FLOOR_DB: f32 = -50.0;
    /// Gain change per 10 ms block of detected speech.
    const RISE_DB: f32 = 0.08;
    const FALL_DB: f32 = 0.4;

    pub(crate) fn new() -> Self {
        Self {
            gain_db: 0.0,
            applied: 1.0,
        }
    }

    /// Levels `block` based on the denoised `speech` signal.
    pub(crate) fn process(&mut self, block: &mut [f32], speech: &[f32], probability: f32) {
        let power = speech.iter().map(|s| s * s).sum::<f32>() / speech.len().max(1) as f32;
        let level_db = linear_to_db(power.sqrt());
        if probability >= Self::SPEECH_PROBABILITY && level_db > Self::SPEECH_FLOOR_DB {
            let error = Self::TARGET_DB - level_db - self.gain_db;
            self.gain_db += error.clamp(-Self::FALL_DB, Self::RISE_DB);
            self.gain_db = self
                .gain_db
                .clamp(*Self::RANGE_DB.start(), *Self::RANGE_DB.end());
        }
        // Ramp inside the block so gain changes are inaudible.
        let step = (db_to_linear(self.gain_db) - self.applied) / block.len().max(1) as f32;
        for sample in block {
            self.applied += step;
            *sample *= self.applied;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, amplitude: f32, frames: usize) -> impl Iterator<Item = f32> {
        (0..frames)
            .map(move |n| (std::f32::consts::TAU * hz * n as f32 / SAMPLE_RATE).sin() * amplitude)
    }

    fn peak_after_settling(samples: impl Iterator<Item = f32>) -> f32 {
        samples.skip(24_000).fold(0.0, |peak, s| peak.max(s.abs()))
    }

    #[test]
    fn high_pass_removes_rumble_and_keeps_speech_band() {
        let gain = |hz| {
            let mut filter = HighPass::new(90.0);
            peak_after_settling(tone(hz, 1.0, 48_000).map(|s| filter.process(s)))
        };
        assert!(gain(25.0) < 0.1);
        assert!((gain(1_000.0) - 1.0).abs() < 0.02);
    }

    #[test]
    fn compressor_reduces_only_loud_signals() {
        let run = |amplitude| {
            let mut compressor = Compressor::new(-20.0, 3.0, 0.0);
            peak_after_settling(tone(500.0, amplitude, 48_000).map(|s| compressor.process(s)))
        };
        assert!((run(0.05) - 0.05).abs() < 0.001);
        assert!(run(0.8) < 0.45);
    }

    #[test]
    fn limiter_never_exceeds_ceiling() {
        let mut limiter = Limiter::new(-1.0);
        let ceiling = db_to_linear(-1.0) + 1e-5;
        assert!(tone(300.0, 4.0, 48_000).all(|s| limiter.process(s).abs() <= ceiling));
        assert_eq!(limiter.process(0.0), 0.0);
    }

    #[test]
    fn auto_gain_levels_speech_and_holds_in_pauses() {
        let mut gain = AutoGain::new();
        for _ in 0..600 {
            let mut block: Vec<f32> = tone(500.0, 0.02, 480).collect();
            let speech = block.clone();
            gain.process(&mut block, &speech, 0.9);
        }
        let reached = gain.gain_db;
        assert!((14.0..18.0).contains(&reached), "{reached}");
        for _ in 0..600 {
            gain.process(&mut [0.001; 480], &[0.001; 480], 0.1);
        }
        assert_eq!(gain.gain_db, reached);
    }
}
