/// Simple time-domain voice features.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceFeatures {
    /// Zero-crossing rate.
    pub zcr: f32,
    /// Estimated spectral centroid proxy (mean absolute).
    pub centroid: f32,
}

impl VoiceFeatures {
    /// Compute features for a block.
    pub fn compute(samples: &[f32]) -> Self {
        if samples.is_empty() {
            return Self {
                zcr: 0.0,
                centroid: 0.0,
            };
        }
        let mut zc = 0u32;
        let mut prev = samples[0] >= 0.0;
        let mut sum_abs = 0.0f32;
        for &s in samples {
            let cur = s >= 0.0;
            if cur != prev {
                zc += 1;
            }
            prev = cur;
            sum_abs += s.abs();
        }
        Self {
            zcr: zc as f32 / samples.len() as f32,
            centroid: sum_abs / samples.len() as f32,
        }
    }
}
