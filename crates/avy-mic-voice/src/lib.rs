//! Voice processing chain for mono 48 kHz speech in 10 ms blocks.
//!
//! High-pass filter, RNNoise noise suppression, automatic gain, compressor and
//! limiter. The chain runs on the session thread, never in an audio callback.

#![deny(missing_docs)]

mod dsp;

use dsp::{AutoGain, Compressor, HighPass, Limiter, db_to_linear};
use nnnoiseless::DenoiseState;

/// Frames per processing block, fixed by the RNNoise model.
pub const FRAMES: usize = DenoiseState::FRAME_SIZE;

const I16_SCALE: f32 = 32_768.0;
const CEILING_DB: f32 = -1.0;

/// Tonal character of the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VoiceProfile {
    /// Light processing for calls and meetings.
    #[default]
    Natural,
    /// Dense, even loudness for recordings and streams.
    Podcast,
    /// Strong low cut and compression for noisy game chat.
    Gaming,
}

impl VoiceProfile {
    fn high_pass(self) -> HighPass {
        HighPass::new(match self {
            Self::Natural => 80.0,
            Self::Podcast => 90.0,
            Self::Gaming => 130.0,
        })
    }

    fn compressor(self) -> Compressor {
        match self {
            Self::Natural => Compressor::new(-16.0, 2.0, 1.0),
            Self::Podcast => Compressor::new(-22.0, 3.0, 5.0),
            Self::Gaming => Compressor::new(-24.0, 4.0, 6.0),
        }
    }
}

/// User-adjustable processing parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceSettings {
    /// Whether filtering, dynamics and the options below are applied. When
    /// disabled only `gain_db` and the safety limiter remain active.
    pub enabled: bool,
    /// Tonal character.
    pub profile: VoiceProfile,
    /// Whether background noise is suppressed.
    pub noise_suppression: bool,
    /// Whether speech is leveled automatically.
    pub auto_gain: bool,
    /// Manual gain in decibels, limited to `-24..=24`.
    pub gain_db: f32,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            profile: VoiceProfile::Natural,
            noise_suppression: true,
            auto_gain: true,
            gain_db: 0.0,
        }
    }
}

/// Stateful voice chain.
pub struct VoiceProcessor {
    settings: VoiceSettings,
    high_pass: HighPass,
    denoiser: Box<DenoiseState<'static>>,
    auto_gain: AutoGain,
    compressor: Compressor,
    limiter: Limiter,
}

impl VoiceProcessor {
    /// Creates a chain with silent history.
    pub fn new(settings: VoiceSettings) -> Self {
        Self {
            settings,
            high_pass: settings.profile.high_pass(),
            denoiser: DenoiseState::new(),
            auto_gain: AutoGain::new(),
            compressor: settings.profile.compressor(),
            limiter: Limiter::new(CEILING_DB),
        }
    }

    /// Applies new settings, keeping filter history where possible.
    pub fn configure(&mut self, settings: VoiceSettings) {
        if settings.profile != self.settings.profile {
            self.high_pass = settings.profile.high_pass();
            self.compressor = settings.profile.compressor();
        }
        if settings.enabled != self.settings.enabled
            || settings.auto_gain != self.settings.auto_gain
        {
            self.auto_gain = AutoGain::new();
        }
        if settings.enabled != self.settings.enabled
            || settings.noise_suppression != self.settings.noise_suppression
        {
            self.denoiser = DenoiseState::new();
        }
        self.settings = settings;
    }

    /// Processes one block in place.
    ///
    /// Noise suppression delays the signal by one block; toggling it therefore
    /// causes a single short discontinuity.
    pub fn process(&mut self, block: &mut [f32; FRAMES]) {
        let settings = self.settings;
        for sample in block.iter_mut() {
            if !sample.is_finite() {
                *sample = 0.0;
            }
        }
        if settings.enabled {
            for sample in block.iter_mut() {
                *sample = self.high_pass.process(*sample);
            }
            if settings.noise_suppression || settings.auto_gain {
                let scaled = block.map(|sample| sample * I16_SCALE);
                let mut denoised = [0.0; FRAMES];
                let probability = self.denoiser.process_frame(&mut denoised, &scaled);
                let denoised = denoised.map(|sample| sample / I16_SCALE);
                if settings.noise_suppression {
                    *block = denoised;
                }
                if settings.auto_gain {
                    self.auto_gain.process(block, &denoised, probability);
                }
            }
            for sample in block.iter_mut() {
                *sample = self.compressor.process(*sample);
            }
        }
        let gain = db_to_linear(settings.gain_db.clamp(-24.0, 24.0));
        for sample in block.iter_mut() {
            *sample = self.limiter.process(*sample * gain);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic white noise in `-1.0..1.0`.
    fn white(state: &mut u32) -> f32 {
        *state ^= *state << 13;
        *state ^= *state >> 17;
        *state ^= *state << 5;
        *state as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    fn run(settings: VoiceSettings, amplitude: f32, blocks: usize) -> f32 {
        let mut processor = VoiceProcessor::new(settings);
        let mut state = 0x1234_5678;
        let (mut input, mut output, mut low) = (0.0, 0.0, 0.0);
        for index in 0..blocks {
            let mut block: [f32; FRAMES] = std::array::from_fn(|_| {
                // Low-pass filtered like room and fan noise.
                low += 0.05 * (white(&mut state) - low);
                low * amplitude
            });
            let before: f32 = block.iter().map(|s| s * s).sum();
            processor.process(&mut block);
            if index >= blocks / 2 {
                input += before;
                output += block.iter().map(|s| s * s).sum::<f32>();
            }
        }
        10.0 * (output / input).log10()
    }

    #[test]
    fn noise_suppression_attenuates_stationary_noise() {
        let suppressed = run(VoiceSettings::default(), 0.1, 400);
        let bypassed = run(
            VoiceSettings {
                noise_suppression: false,
                ..VoiceSettings::default()
            },
            0.1,
            400,
        );
        println!("noise gain: suppressed={suppressed:.1} dB bypassed={bypassed:.1} dB");
        assert!(bypassed < 3.0, "noise must not be amplified");
        assert!(suppressed < bypassed - 15.0);
    }

    #[test]
    fn disabled_chain_is_transparent_apart_from_gain() {
        let settings = VoiceSettings {
            enabled: false,
            gain_db: 6.0,
            ..VoiceSettings::default()
        };
        let mut processor = VoiceProcessor::new(settings);
        let mut block = [0.1; FRAMES];
        processor.process(&mut block);
        assert!(block.iter().all(|s| (s - 0.199_526).abs() < 1e-4));
    }

    #[test]
    fn output_is_bounded_and_finite_for_hostile_input() {
        for profile in [
            VoiceProfile::Natural,
            VoiceProfile::Podcast,
            VoiceProfile::Gaming,
        ] {
            let mut processor = VoiceProcessor::new(VoiceSettings {
                gain_db: 1_000.0,
                ..VoiceSettings::default()
            });
            processor.configure(VoiceSettings {
                profile,
                ..VoiceSettings::default()
            });
            for value in [f32::NAN, f32::INFINITY, 1.0, -1.0, 0.0] {
                let mut block = [value; FRAMES];
                processor.process(&mut block);
                assert!(block.iter().all(|s| s.is_finite() && s.abs() <= 0.892));
            }
        }
    }
}
