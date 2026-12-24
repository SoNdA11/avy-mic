//! Audio mixer and routing primitives.

#![deny(missing_docs)]

/// Mixer channel.
#[derive(Debug, Clone, Copy)]
pub struct Channel {
    /// Gain multiplier.
    pub gain: f32,
    /// Muted.
    pub muted: bool,
    /// Soloed.
    pub soloed: bool,
}

impl Channel {
    /// Create a channel.
    pub fn new(gain: f32) -> Self {
        Self {
            gain,
            muted: false,
            soloed: false,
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

/// Simple mixer summing channels.
pub struct Mixer {
    channels: Vec<Channel>,
}

impl Mixer {
    /// Create a mixer with n channels.
    pub fn new(n: usize) -> Self {
        Self {
            channels: (0..n).map(|_| Channel::new(1.0)).collect(),
        }
    }

    /// Get mutable channel.
    pub fn channel_mut(&mut self, idx: usize) -> Option<&mut Channel> {
        self.channels.get_mut(idx)
    }

    /// Mix input slices (one per channel) into output.
    pub fn mix(&self, inputs: &[&[f32]], output: &mut [f32]) {
        let any_solo = self.channels.iter().any(|c| c.soloed);
        for o in output.iter_mut() {
            *o = 0.0;
        }
        for (i, ch) in self.channels.iter().enumerate() {
            if let Some(input) = inputs.get(i) {
                for (o, &s) in output.iter_mut().zip(input.iter()) {
                    *o += ch.process(s, any_solo);
                }
            }
        }
    }
}
