/// First-order high-pass filter.
#[derive(Debug, Clone, Copy)]
pub struct HighPassFilter {
    alpha: f32,
    prev_x: f32,
    prev_y: f32,
}

impl HighPassFilter {
    /// Create a filter for the given cutoff and sample rate.
    pub fn new(cutoff_hz: f32, sample_rate: f32) -> Self {
        let rc = 1.0 / (2.0 * std::f32::consts::PI * cutoff_hz);
        let dt = 1.0 / sample_rate;
        let alpha = rc / (rc + dt);
        Self {
            alpha,
            prev_x: 0.0,
            prev_y: 0.0,
        }
    }

    /// Process one sample.
    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.alpha * (self.prev_y + x - self.prev_x);
        self.prev_x = x;
        self.prev_y = y;
        y
    }
}

/// Simple compressor.
#[derive(Debug, Clone, Copy)]
pub struct Compressor {
    threshold_db: f32,
    ratio: f32,
    attack: f32,
    release: f32,
    envelope: f32,
}

impl Compressor {
    /// Create a compressor.
    pub fn new(
        threshold_db: f32,
        ratio: f32,
        attack_ms: f32,
        release_ms: f32,
        sample_rate: f32,
    ) -> Self {
        Self {
            threshold_db,
            ratio,
            attack: (-1.0 / (attack_ms * 0.001 * sample_rate)).exp(),
            release: (-1.0 / (release_ms * 0.001 * sample_rate)).exp(),
            envelope: 0.0,
        }
    }

    /// Process one sample.
    pub fn process(&mut self, x: f32) -> f32 {
        let level = x.abs();
        if level > self.envelope {
            self.envelope = self.attack * self.envelope + (1.0 - self.attack) * level;
        } else {
            self.envelope = self.release * self.envelope + (1.0 - self.release) * level;
        }
        let level_db = 20.0 * self.envelope.max(1e-6).log10();
        if level_db > self.threshold_db {
            let over = level_db - self.threshold_db;
            let gain_db = over * (1.0 - 1.0 / self.ratio);
            x * 10.0f32.powf(-gain_db / 20.0)
        } else {
            x
        }
    }
}

/// Brickwall limiter.
#[derive(Debug, Clone, Copy)]
pub struct Limiter {
    ceiling: f32,
}

impl Limiter {
    /// Create a limiter with ceiling in linear amplitude.
    pub fn new(ceiling_db: f32) -> Self {
        Self {
            ceiling: 10.0f32.powf(ceiling_db / 20.0),
        }
    }

    /// Process one sample.
    pub fn process(&mut self, x: f32) -> f32 {
        x.clamp(-self.ceiling, self.ceiling)
    }
}

/// Adaptive noise gate.
#[derive(Debug, Clone, Copy)]
pub struct NoiseGate {
    threshold: f32,
    attack: f32,
    release: f32,
    gain: f32,
}

impl NoiseGate {
    /// Create a gate.
    pub fn new(threshold_db: f32, attack_ms: f32, release_ms: f32, sample_rate: f32) -> Self {
        Self {
            threshold: 10.0f32.powf(threshold_db / 20.0),
            attack: (-1.0 / (attack_ms * 0.001 * sample_rate)).exp(),
            release: (-1.0 / (release_ms * 0.001 * sample_rate)).exp(),
            gain: 0.0,
        }
    }

    /// Process one sample.
    pub fn process(&mut self, x: f32) -> f32 {
        let level = x.abs();
        let target = if level > self.threshold { 1.0 } else { 0.0 };
        if target > self.gain {
            self.gain = self.attack * self.gain + (1.0 - self.attack) * target;
        } else {
            self.gain = self.release * self.gain + (1.0 - self.release) * target;
        }
        x * self.gain
    }
}
