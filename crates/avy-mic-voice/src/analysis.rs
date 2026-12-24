/// Voice analysis metrics for a block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceAnalysis {
    /// RMS level in linear amplitude.
    pub rms: f32,
    /// Peak absolute level in linear amplitude.
    pub peak: f32,
    /// Whether clipping was detected.
    pub clipping: bool,
    /// Voice activity detected.
    pub vad: bool,
    /// Estimated noise floor (linear).
    pub noise_floor: f32,
    /// Estimated signal-to-noise ratio in dB.
    pub snr_db: f32,
    /// Whether the block is effectively silent.
    pub silence: bool,
}

impl VoiceAnalysis {
    /// Analyze a mono f32 block.
    pub fn analyze(samples: &[f32]) -> Self {
        if samples.is_empty() {
            return Self {
                rms: 0.0,
                peak: 0.0,
                clipping: false,
                vad: false,
                noise_floor: 0.0,
                snr_db: 0.0,
                silence: true,
            };
        }
        let mut sum_sq = 0.0f32;
        let mut peak = 0.0f32;
        let mut clipping = false;
        for &s in samples {
            let a = s.abs();
            if a > peak {
                peak = a;
            }
            if a >= 0.999 {
                clipping = true;
            }
            sum_sq += s * s;
        }
        let rms = (sum_sq / samples.len() as f32).sqrt();
        let silence = rms < 1e-4;
        let vad = rms > 1e-3;
        let noise_floor = rms * 0.1;
        let snr_db = if noise_floor > 0.0 {
            20.0 * (rms / noise_floor).log10()
        } else {
            0.0
        };
        Self {
            rms,
            peak,
            clipping,
            vad,
            noise_floor,
            snr_db,
            silence,
        }
    }
}
