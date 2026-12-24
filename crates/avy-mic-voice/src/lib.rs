//! Voice Studio processing primitives.

#![deny(missing_docs)]

mod ab;
mod adaptive;
mod analysis;
mod chain;
mod deesser;
mod dsp;
mod error;
mod features;
mod ns_eval;
mod profile;

pub use ab::LoudnessCompensator;
pub use adaptive::AdaptiveController;
pub use analysis::VoiceAnalysis;
pub use chain::VoiceChain;
pub use deesser::DeEsser;
pub use dsp::{Compressor, HighPassFilter, Limiter, NoiseGate};
pub use error::VoiceError;
pub use features::VoiceFeatures;
pub use ns_eval::NsEvaluation;
pub use profile::{QualityMode, VoiceProfile};

/// Process a mono f32 block through the voice pipeline.
pub fn process_block(
    samples: &mut [f32],
    hpf: &mut HighPassFilter,
    gate: &mut NoiseGate,
    compressor: &mut Compressor,
    limiter: &mut Limiter,
    output_gain: f32,
) {
    for s in samples.iter_mut() {
        let mut x = *s;
        x = hpf.process(x);
        x = gate.process(x);
        x = compressor.process(x);
        x = limiter.process(x);
        *s = x * output_gain;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analysis_silence() {
        let a = VoiceAnalysis::analyze(&[0.0; 4]);
        assert!(a.silence);
    }

    #[test]
    fn process_no_panic() {
        let mut buf = vec![0.5f32; 8];
        let mut hpf = HighPassFilter::new(80.0, 48000.0);
        let mut gate = NoiseGate::new(-40.0, 5.0, 50.0, 48000.0);
        let mut comp = Compressor::new(-20.0, 2.5, 10.0, 100.0, 48000.0);
        let mut lim = Limiter::new(-1.0);
        process_block(&mut buf, &mut hpf, &mut gate, &mut comp, &mut lim, 1.0);
    }
}

/// Simple spectral-subtraction-style noise suppressor (deterministic, no FFT).
pub mod ns {
    /// Noise suppressor.
    #[derive(Debug, Clone, Copy)]
    pub struct NoiseSuppressor {
        noise_floor: f32,
        alpha: f32,
    }

    impl NoiseSuppressor {
        /// Create a suppressor.
        pub fn new(alpha: f32) -> Self {
            Self {
                noise_floor: 0.0,
                alpha,
            }
        }

        /// Process one sample.
        pub fn process(&mut self, x: f32) -> f32 {
            let level = x.abs();
            self.noise_floor = self.alpha * self.noise_floor + (1.0 - self.alpha) * level;
            let gain = if level > self.noise_floor * 2.0 {
                1.0
            } else {
                0.0
            };
            x * gain
        }
    }
}
