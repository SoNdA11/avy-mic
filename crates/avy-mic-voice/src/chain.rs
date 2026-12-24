use crate::dsp::{Compressor, HighPassFilter, Limiter, NoiseGate};
use crate::profile::VoiceProfile;

/// A configured voice processing chain.
/// A configured voice processing chain.
pub struct VoiceChain {
    /// High-pass filter.
    pub hpf: HighPassFilter,
    /// Noise gate.
    pub gate: NoiseGate,
    /// Compressor.
    pub compressor: Compressor,
    /// Limiter.
    pub limiter: Limiter,
    /// Output gain.
    pub output_gain: f32,
}

impl VoiceChain {
    /// Build a chain for a profile at the given sample rate.
    pub fn for_profile(profile: VoiceProfile, sample_rate: f32) -> Self {
        match profile {
            VoiceProfile::Adaptive | VoiceProfile::Natural => Self {
                hpf: HighPassFilter::new(80.0, sample_rate),
                gate: NoiseGate::new(-40.0, 5.0, 50.0, sample_rate),
                compressor: Compressor::new(-20.0, 2.5, 10.0, 100.0, sample_rate),
                limiter: Limiter::new(-1.0),
                output_gain: 1.0,
            },
            VoiceProfile::Podcast | VoiceProfile::Studio => Self {
                hpf: HighPassFilter::new(100.0, sample_rate),
                gate: NoiseGate::new(-35.0, 3.0, 80.0, sample_rate),
                compressor: Compressor::new(-18.0, 3.0, 8.0, 120.0, sample_rate),
                limiter: Limiter::new(-1.0),
                output_gain: 1.0,
            },
            VoiceProfile::Gaming => Self {
                hpf: HighPassFilter::new(120.0, sample_rate),
                gate: NoiseGate::new(-30.0, 2.0, 40.0, sample_rate),
                compressor: Compressor::new(-16.0, 4.0, 5.0, 60.0, sample_rate),
                limiter: Limiter::new(-1.0),
                output_gain: 1.0,
            },
            VoiceProfile::Custom => Self {
                hpf: HighPassFilter::new(80.0, sample_rate),
                gate: NoiseGate::new(-40.0, 5.0, 50.0, sample_rate),
                compressor: Compressor::new(-20.0, 2.5, 10.0, 100.0, sample_rate),
                limiter: Limiter::new(-1.0),
                output_gain: 1.0,
            },
        }
    }
}
