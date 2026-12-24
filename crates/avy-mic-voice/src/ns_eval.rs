/// Noise suppression evaluation metrics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NsEvaluation {
    /// Input SNR estimate in dB.
    pub input_snr_db: f32,
    /// Output SNR estimate in dB.
    pub output_snr_db: f32,
}

impl NsEvaluation {
    /// Evaluate by comparing RMS of signal vs noise estimate.
    pub fn evaluate(input_rms: f32, output_rms: f32, noise_rms: f32) -> Self {
        let in_snr = if noise_rms > 0.0 {
            20.0 * (input_rms / noise_rms).log10()
        } else {
            0.0
        };
        let out_noise = noise_rms * 0.5;
        let out_snr = if out_noise > 0.0 {
            20.0 * (output_rms / out_noise).log10()
        } else {
            0.0
        };
        Self {
            input_snr_db: in_snr,
            output_snr_db: out_snr,
        }
    }
}
