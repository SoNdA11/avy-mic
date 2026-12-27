//! Output routing and destination mapping.

use avy_mic_mixer::Destination;
use avy_mic_soundboard::SoundDestination;

/// Output routing for a receive session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Routing {
    /// Local playback only.
    #[default]
    LocalOnly,
    /// Virtual microphone only; no local output device is opened.
    VirtualOnly,
    /// Independent local monitoring and virtual microphone outputs.
    Both,
}

impl Routing {
    /// Derives routing from the CLI flags: `--virtual-mic` and an explicit
    /// `--output` select both destinations.
    pub const fn select(virtual_mic: bool, local_output_requested: bool) -> Self {
        match (virtual_mic, local_output_requested) {
            (false, _) => Self::LocalOnly,
            (true, false) => Self::VirtualOnly,
            (true, true) => Self::Both,
        }
    }

    /// Whether the virtual microphone output is enabled.
    pub const fn virtual_mic_enabled(self) -> bool {
        matches!(self, Self::VirtualOnly | Self::Both)
    }

    /// Whether the local monitoring output is enabled.
    pub const fn local_enabled(self) -> bool {
        matches!(self, Self::LocalOnly | Self::Both)
    }

    /// Mixer destination for the processed voice channel.
    pub const fn mixer_destination(self) -> Destination {
        match self {
            Self::LocalOnly => Destination::Local,
            Self::VirtualOnly => Destination::VirtualMic,
            Self::Both => Destination::Both,
        }
    }

    /// Soundboard destination for pads.
    pub const fn soundboard_destination(self) -> SoundDestination {
        match self {
            Self::LocalOnly => SoundDestination::Local,
            Self::VirtualOnly => SoundDestination::VirtualMic,
            Self::Both => SoundDestination::Both,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routing_selects_destinations() {
        assert_eq!(Routing::select(false, false), Routing::LocalOnly);
        assert_eq!(Routing::select(false, true), Routing::LocalOnly);

        let virtual_only = Routing::select(true, false);
        assert_eq!(virtual_only, Routing::VirtualOnly);
        assert!(virtual_only.virtual_mic_enabled());
        assert!(!virtual_only.local_enabled());
        assert_eq!(virtual_only.mixer_destination(), Destination::VirtualMic);
        assert_eq!(
            virtual_only.soundboard_destination(),
            SoundDestination::VirtualMic
        );

        let both = Routing::select(true, true);
        assert_eq!(both, Routing::Both);
        assert!(both.virtual_mic_enabled());
        assert!(both.local_enabled());
        assert_eq!(both.mixer_destination(), Destination::Both);
        assert_eq!(both.soundboard_destination(), SoundDestination::Both);

        let local_only = Routing::select(false, false);
        assert_eq!(local_only.mixer_destination(), Destination::Local);
        assert_eq!(local_only.soundboard_destination(), SoundDestination::Local);
    }
}
