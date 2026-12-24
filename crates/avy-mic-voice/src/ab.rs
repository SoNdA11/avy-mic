/// Loudness compensation helper for A/B comparison.
#[derive(Debug, Clone, Copy)]
pub struct LoudnessCompensator {
    target_rms: f32,
}

impl LoudnessCompensator {
    /// Create with target RMS.
    pub fn new(target_rms: f32) -> Self {
        Self { target_rms }
    }

    /// Compute gain to match target RMS.
    pub fn gain_for(&self, rms: f32) -> f32 {
        if rms <= 1e-6 {
            1.0
        } else {
            self.target_rms / rms
        }
    }
}
