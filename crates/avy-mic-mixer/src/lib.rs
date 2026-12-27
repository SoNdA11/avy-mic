//! Audio mixer and routing primitives.

#![deny(missing_docs)]

use thiserror::Error;

/// Destination of a mixed channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    /// Route to the virtual microphone output.
    VirtualMic,
    /// Route to local speakers/headphones.
    Local,
    /// Route to both virtual mic and local output.
    Both,
}

/// Mixer channel.
#[derive(Debug, Clone, Copy)]
pub struct Channel {
    /// Gain multiplier.
    pub gain: f32,
    /// Muted.
    pub muted: bool,
    /// Soloed.
    pub soloed: bool,
    /// Destination routing.
    pub destination: Destination,
}

impl Channel {
    /// Create a channel routed to both destinations.
    pub fn new(gain: f32) -> Self {
        Self {
            gain,
            muted: false,
            soloed: false,
            destination: Destination::Both,
        }
    }

    /// Apply gain/mute to a sample.
    pub fn process(&self, x: f32, any_solo: bool) -> f32 {
        if self.muted || (any_solo && !self.soloed) {
            0.0
        } else {
            x * self.gain
        }
    }
}

/// Errors returned by the mixer.
#[derive(Debug, Error)]
pub enum MixerError {
    /// Channel index out of range.
    #[error("channel index out of range: {0}")]
    ChannelIndex(usize),
}

/// Peak metering state for a destination.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PeakMeter {
    /// Peak absolute sample level.
    pub peak: f32,
    /// Peak in dBFS; negative infinity for silence.
    pub peak_dbfs: f32,
}

impl Default for PeakMeter {
    fn default() -> Self {
        Self {
            peak: 0.0,
            peak_dbfs: f32::NEG_INFINITY,
        }
    }
}

impl PeakMeter {
    /// Update the meter with a block.
    pub fn update(&mut self, samples: &[f32]) {
        let mut peak = 0.0f32;
        for &s in samples {
            let a = s.abs();
            if a > peak {
                peak = a;
            }
        }
        self.peak = peak;
        self.peak_dbfs = if peak > 0.0 {
            20.0 * peak.log10()
        } else {
            f32::NEG_INFINITY
        };
    }
}

/// Simple mixer summing channels to independent destinations.
pub struct Mixer {
    channels: Vec<Channel>,
    virtual_mic_meter: PeakMeter,
    local_meter: PeakMeter,
}

impl Mixer {
    /// Create a mixer with n channels.
    pub fn new(n: usize) -> Self {
        Self {
            channels: (0..n).map(|_| Channel::new(1.0)).collect(),
            virtual_mic_meter: PeakMeter::default(),
            local_meter: PeakMeter::default(),
        }
    }

    /// Get mutable channel by index.
    pub fn channel_mut(&mut self, idx: usize) -> Result<&mut Channel, MixerError> {
        self.channels
            .get_mut(idx)
            .ok_or(MixerError::ChannelIndex(idx))
    }

    /// Mix input slices (one per channel) into per-destination outputs.
    ///
    /// `virtual_mic_out` and `local_out` are filled with the summed routed audio.
    pub fn mix(&mut self, inputs: &[&[f32]], virtual_mic_out: &mut [f32], local_out: &mut [f32]) {
        let any_solo = self.channels.iter().any(|c| c.soloed);

        for o in virtual_mic_out.iter_mut() {
            *o = 0.0;
        }
        for o in local_out.iter_mut() {
            *o = 0.0;
        }

        for (i, ch) in self.channels.iter().enumerate() {
            let input = match inputs.get(i) {
                Some(input) => input,
                None => continue,
            };
            let r#virtual = matches!(ch.destination, Destination::VirtualMic | Destination::Both);
            let r#local = matches!(ch.destination, Destination::Local | Destination::Both);
            for (idx, &s) in input.iter().enumerate() {
                let processed = ch.process(s, any_solo);
                if r#virtual && let Some(o) = virtual_mic_out.get_mut(idx) {
                    *o += processed;
                }
                if r#local && let Some(o) = local_out.get_mut(idx) {
                    *o += processed;
                }
            }
        }

        self.virtual_mic_meter.update(virtual_mic_out);
        self.local_meter.update(local_out);
    }

    /// Peak meter for the virtual microphone destination.
    pub fn virtual_mic_meter(&self) -> PeakMeter {
        self.virtual_mic_meter
    }

    /// Peak meter for the local destination.
    pub fn local_meter(&self) -> PeakMeter {
        self.local_meter
    }
}

impl Default for Mixer {
    fn default() -> Self {
        Self::new(4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mix_routes_to_destinations() {
        let mut mixer = Mixer::new(2);
        mixer.channel_mut(0).unwrap().destination = Destination::VirtualMic;
        mixer.channel_mut(1).unwrap().destination = Destination::Local;

        let input0 = [0.5f32; 4];
        let input1 = [0.25f32; 4];
        let mut vm = [0.0f32; 4];
        let mut local = [0.0f32; 4];
        mixer.mix(&[&input0, &input1], &mut vm, &mut local);

        assert!(vm.iter().all(|&v| (v - 0.5).abs() < 1e-6));
        assert!(local.iter().all(|&v| (v - 0.25).abs() < 1e-6));
    }

    #[test]
    fn mix_both_routes_to_both() {
        let mut mixer = Mixer::new(1);
        let input = [1.0f32; 4];
        let mut vm = [0.0f32; 4];
        let mut local = [0.0f32; 4];
        mixer.mix(&[&input], &mut vm, &mut local);
        assert!(vm.iter().all(|&v| v == 1.0));
        assert!(local.iter().all(|&v| v == 1.0));
    }

    #[test]
    fn mute_silences_channel() {
        let mut mixer = Mixer::new(1);
        mixer.channel_mut(0).unwrap().muted = true;
        let input = [1.0f32; 4];
        let mut vm = [0.0f32; 4];
        let mut local = [0.0f32; 4];
        mixer.mix(&[&input], &mut vm, &mut local);
        assert!(vm.iter().all(|&v| v == 0.0));
        assert!(local.iter().all(|&v| v == 0.0));
    }
}
