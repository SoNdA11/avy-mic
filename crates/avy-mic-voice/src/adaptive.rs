use crate::analysis::VoiceAnalysis;

/// Deterministic adaptive controller.
#[derive(Debug, Clone, Copy)]
pub struct AdaptiveController {
    output_gain: f32,
    smoothing: f32,
}

impl AdaptiveController {
    /// Create a controller.
    pub fn new() -> Self {
        Self {
            output_gain: 1.0,
            smoothing: 0.05,
        }
    }

    /// Update parameters based on analysis; returns output gain.
    pub fn update(&mut self, analysis: &VoiceAnalysis) -> f32 {
        let target = if analysis.clipping {
            0.8
        } else if analysis.silence {
            1.0
        } else if analysis.snr_db < 10.0 {
            0.9
        } else {
            1.0
        };
        self.output_gain += (target - self.output_gain) * self.smoothing;
        self.output_gain
    }
}

impl Default for AdaptiveController {
    fn default() -> Self {
        Self::new()
    }
}
