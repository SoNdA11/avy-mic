//! User settings. The session token is deliberately not part of them.

use std::net::{Ipv4Addr, SocketAddr};

use avy_mic_host::Routing;
use avy_mic_voice::{VoiceProfile, VoiceSettings};
use serde::{Deserialize, Serialize};

use crate::error::DesktopError;

/// Who may reach the receiver. Every client needs the token either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Network {
    Lan,
    Local,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum RoutingChoice {
    LocalOnly,
    VirtualOnly,
    Both,
}

impl From<RoutingChoice> for Routing {
    fn from(choice: RoutingChoice) -> Self {
        match choice {
            RoutingChoice::LocalOnly => Self::LocalOnly,
            RoutingChoice::VirtualOnly => Self::VirtualOnly,
            RoutingChoice::Both => Self::Both,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ProfileChoice {
    Natural,
    Podcast,
    Gaming,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct VoiceChoice {
    pub enabled: bool,
    pub profile: ProfileChoice,
    pub noise_suppression: bool,
    pub auto_gain: bool,
    pub gain_db: f32,
}

impl Default for VoiceChoice {
    fn default() -> Self {
        let engine = VoiceSettings::default();
        Self {
            enabled: engine.enabled,
            profile: ProfileChoice::Natural,
            noise_suppression: engine.noise_suppression,
            auto_gain: engine.auto_gain,
            gain_db: engine.gain_db,
        }
    }
}

impl From<&VoiceChoice> for VoiceSettings {
    fn from(choice: &VoiceChoice) -> Self {
        Self {
            enabled: choice.enabled,
            profile: match choice.profile {
                ProfileChoice::Natural => VoiceProfile::Natural,
                ProfileChoice::Podcast => VoiceProfile::Podcast,
                ProfileChoice::Gaming => VoiceProfile::Gaming,
            },
            noise_suppression: choice.noise_suppression,
            auto_gain: choice.auto_gain,
            gain_db: choice.gain_db,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Settings {
    pub network: Network,
    pub port: u16,
    pub routing: RoutingChoice,
    /// Local output device; `None` follows the system default.
    pub output: Option<String>,
    pub voice: VoiceChoice,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            network: Network::Lan,
            port: 47_800,
            // The virtual microphone needs PipeWire.
            routing: if cfg!(target_os = "linux") {
                RoutingChoice::VirtualOnly
            } else {
                RoutingChoice::LocalOnly
            },
            output: None,
            voice: VoiceChoice::default(),
        }
    }
}

impl Settings {
    pub(crate) fn validate(&self) -> Result<(), DesktopError> {
        if self.port == 0 {
            return Err(DesktopError::Invalid("the port must not be zero"));
        }
        if !self.voice.gain_db.is_finite() {
            return Err(DesktopError::Invalid("the gain must be a number"));
        }
        Ok(())
    }

    pub(crate) fn listen(&self) -> SocketAddr {
        let ip = match self.network {
            Network::Lan => Ipv4Addr::UNSPECIFIED,
            Network::Local => Ipv4Addr::LOCALHOST,
        };
        (ip, self.port).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_use_defaults_and_choices_round_trip() {
        let settings: Settings = serde_json::from_str(
            r#"{"network":"local","port":5000,"voice":{"profile":"gaming"},"retired":1}"#,
        )
        .unwrap();
        assert_eq!(settings.listen(), "127.0.0.1:5000".parse().unwrap());
        assert_eq!(settings.voice.profile, ProfileChoice::Gaming);
        assert!(settings.voice.noise_suppression);
        let json = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), settings);
        assert!(!json.contains("token"));
    }

    #[test]
    fn unusable_values_are_rejected() {
        let mut settings = Settings::default();
        settings.validate().unwrap();
        settings.port = 0;
        assert!(settings.validate().is_err());
        settings.port = 1;
        settings.voice.gain_db = f32::NAN;
        assert!(settings.validate().is_err());
    }
}
