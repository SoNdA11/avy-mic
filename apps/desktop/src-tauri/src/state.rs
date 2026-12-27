//! Application state behind the Tauri commands.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use avy_mic_host::{
    LiveSettings, PadConfig, Pairing, ReceiveConfig, Routing, SOURCE_NAME, SoundboardHandle,
};
use avy_mic_protocol::SessionToken;
use serde::{Deserialize, Serialize};

use crate::error::DesktopError;
use crate::library::Library;
use crate::session::SessionThread;
use crate::settings::Settings;
use crate::storage;

/// Playout depth limits in 10 ms blocks; the depth in use adapts to the network.
const MIN_DEPTH_BLOCKS: u32 = 2;
const MAX_DEPTH_BLOCKS: u32 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SessionState {
    Idle,
    /// Listening, no phone is streaming.
    Waiting,
    Streaming,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Pad {
    pub id: String,
    pub label: String,
    pub gain: f32,
    pub looping: bool,
}

impl From<PadConfig> for Pad {
    fn from(pad: PadConfig) -> Self {
        Self {
            id: pad.id,
            label: pad.label,
            gain: pad.gain,
            looping: pad.looping,
        }
    }
}

impl From<Pad> for PadConfig {
    fn from(pad: Pad) -> Self {
        Self {
            id: pad.id,
            label: pad.label,
            gain: pad.gain,
            looping: pad.looping,
        }
    }
}

/// Values shown while a session is running. Levels are `None` for silence.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Diagnostics {
    pub elapsed_ms: u64,
    pub peer: Option<String>,
    pub session_id: Option<String>,
    pub voice_dbfs: Option<f32>,
    pub output_dbfs: Option<f32>,
    pub latency_ms: f64,
    pub jitter_ms: f64,
    pub audio_packets: u64,
    pub audio_kbps: f64,
    pub lost_packets: u64,
    pub concealed_blocks: u64,
    pub interruptions: u64,
    pub rejected_packets: u64,
    pub stream_errors: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    pub state: SessionState,
    pub error: Option<String>,
    pub listen: Option<String>,
    /// Name under which applications find the virtual microphone.
    pub virtual_mic: Option<&'static str>,
    pub muted: bool,
    pub diagnostics: Option<Diagnostics>,
    pub pads: Vec<Pad>,
}

/// Contains the session token; requested only when the user opens it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PairingDetails {
    pub host: String,
    pub port: u16,
    pub token: String,
    pub qr_svg: Option<String>,
}

struct Inner {
    settings: Settings,
    /// Kept for the lifetime of the process so a phone can reconnect.
    token: SessionToken,
    muted: bool,
    session: Option<SessionThread>,
    /// Whether audio arrived since the previous status request.
    last_packets: u64,
    idle_polls: u32,
}

pub(crate) struct AppState {
    inner: Mutex<Inner>,
    library: Mutex<Library>,
    /// Usable without waiting for an import that holds the library lock.
    soundboard: SoundboardHandle,
    settings_path: PathBuf,
}

impl AppState {
    pub(crate) fn open(directory: &Path) -> Result<Self, DesktopError> {
        let settings_path = directory.join("settings.json");
        let library = Library::open(directory.join("sounds"))?;
        Ok(Self {
            inner: Mutex::new(Inner {
                settings: storage::load(&settings_path),
                token: SessionToken::generate()?,
                muted: false,
                session: None,
                last_packets: 0,
                idle_polls: 0,
            }),
            soundboard: library.soundboard().clone(),
            library: Mutex::new(library),
            settings_path,
        })
    }

    pub(crate) fn status(&self) -> Result<Status, DesktopError> {
        let mut inner = self.lock()?;
        let pads = self.soundboard.pads().into_iter().map(Pad::from).collect();
        let mut status = Status {
            state: SessionState::Idle,
            error: None,
            listen: None,
            virtual_mic: None,
            muted: inner.muted,
            diagnostics: None,
            pads,
        };
        let Some(session) = &inner.session else {
            return Ok(status);
        };
        let info = session.info();
        status.listen = Some(info.listen.to_string());
        status.virtual_mic = info.virtual_mic_playback.as_ref().map(|_| SOURCE_NAME);
        status.error = session.error();
        status.diagnostics = session.snapshot().map(diagnostics);

        let packets = status.diagnostics.as_ref().map_or(0, |d| d.audio_packets);
        inner.idle_polls = if packets > inner.last_packets {
            0
        } else {
            inner.idle_polls.saturating_add(1)
        };
        inner.last_packets = packets;
        status.state = if status.error.is_some() {
            SessionState::Failed
        } else if packets > 0 && inner.idle_polls < 4 {
            SessionState::Streaming
        } else {
            SessionState::Waiting
        };
        Ok(status)
    }

    pub(crate) fn start(&self) -> Result<(), DesktopError> {
        let mut inner = self.lock()?;
        if let Some(session) = &inner.session {
            if session.error().is_none() {
                return Err(DesktopError::AlreadyRunning);
            }
            inner.session = None;
        }
        let settings = &inner.settings;
        settings.validate()?;
        let config = ReceiveConfig {
            listen: settings.listen(),
            token: inner.token.clone(),
            host: None,
            output: settings.output.clone(),
            routing: Routing::from(settings.routing),
            max_depth_blocks: MAX_DEPTH_BLOCKS,
            min_depth_blocks: MIN_DEPTH_BLOCKS,
            soundboard: self.soundboard.clone(),
            live: live_settings(&inner),
        };
        inner.session = Some(SessionThread::start(config)?);
        inner.last_packets = 0;
        inner.idle_polls = 0;
        Ok(())
    }

    /// Stops the session, if any, and waits until its devices are closed.
    pub(crate) fn stop(&self) -> Result<(), DesktopError> {
        self.lock()?.session = None;
        self.soundboard.stop_all();
        Ok(())
    }

    pub(crate) fn settings(&self) -> Result<Settings, DesktopError> {
        Ok(self.lock()?.settings.clone())
    }

    /// Saves the settings. Voice changes apply immediately, connection and
    /// routing changes with the next session.
    pub(crate) fn update_settings(&self, settings: Settings) -> Result<(), DesktopError> {
        settings.validate()?;
        let mut inner = self.lock()?;
        storage::save(&self.settings_path, &settings)?;
        inner.settings = settings;
        apply_live(&inner);
        Ok(())
    }

    pub(crate) fn set_muted(&self, muted: bool) -> Result<(), DesktopError> {
        let mut inner = self.lock()?;
        inner.muted = muted;
        apply_live(&inner);
        Ok(())
    }

    /// Returns `None` when only this computer can connect.
    pub(crate) fn pairing(&self) -> Result<Option<PairingDetails>, DesktopError> {
        let inner = self.lock()?;
        let pairing = Pairing::new(inner.settings.listen(), &inner.token);
        Ok(pairing.map(|pairing| PairingDetails {
            host: pairing.address.ip().to_string(),
            port: pairing.address.port(),
            token: inner.token.to_hex(),
            qr_svg: pairing.qr_svg(),
        }))
    }

    /// Replaces the token, which locks out every paired phone.
    pub(crate) fn renew_token(&self) -> Result<(), DesktopError> {
        let mut inner = self.lock()?;
        if inner.session.is_some() {
            return Err(DesktopError::Invalid(
                "stop the session before renewing the pairing code",
            ));
        }
        inner.token = SessionToken::generate()?;
        Ok(())
    }

    pub(crate) fn soundboard(&self) -> &SoundboardHandle {
        &self.soundboard
    }

    pub(crate) fn library(&self) -> Result<MutexGuard<'_, Library>, DesktopError> {
        self.library.lock().map_err(|_| DesktopError::Poisoned)
    }

    fn lock(&self) -> Result<MutexGuard<'_, Inner>, DesktopError> {
        self.inner.lock().map_err(|_| DesktopError::Poisoned)
    }
}

fn live_settings(inner: &Inner) -> LiveSettings {
    LiveSettings {
        voice: (&inner.settings.voice).into(),
        muted: inner.muted,
    }
}

fn apply_live(inner: &Inner) {
    if let Some(session) = &inner.session {
        session.live().set(live_settings(inner));
    }
}

fn diagnostics(
    (snapshot, elapsed): (avy_mic_host::SessionSnapshot, std::time::Duration),
) -> Diagnostics {
    let receiver = snapshot.receiver;
    let output = if snapshot.virtual_mic.is_some() {
        snapshot.virtual_mic_meter
    } else {
        snapshot.local_meter
    };
    let finite = |value: f32| value.is_finite().then_some(value);
    let audio_seconds = receiver.audio_packets as f64 / 100.0;
    Diagnostics {
        elapsed_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        peer: receiver.peer.map(|peer| peer.ip().to_string()),
        session_id: receiver.session_id.map(|id| id.to_string()),
        voice_dbfs: finite(snapshot.voice_meter.peak_dbfs),
        output_dbfs: finite(output.peak_dbfs),
        latency_ms: snapshot.buffered_ms,
        jitter_ms: snapshot.jitter.arrival_jitter_us as f64 / 1_000.0,
        audio_packets: receiver.audio_packets,
        audio_kbps: if audio_seconds > 0.0 {
            receiver.audio_bytes as f64 * 8.0 / 1_000.0 / audio_seconds
        } else {
            0.0
        },
        lost_packets: receiver.lost_packets,
        concealed_blocks: snapshot.jitter.concealed_blocks,
        interruptions: snapshot.jitter.underruns,
        rejected_packets: receiver.handshake_failures
            + receiver.auth_failures
            + receiver.invalid_packets
            + receiver.unauthorized_peer_packets,
        stream_errors: [snapshot.virtual_mic, snapshot.local]
            .into_iter()
            .flatten()
            .map(|output| output.stream_errors)
            .sum(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::thread;
    use std::time::{Duration, Instant};

    use avy_mic_host::BEEP_PAD_ID;
    use avy_mic_stream::StreamSender;

    use super::*;
    use crate::settings::{Network, RoutingChoice};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("avy-mic-{name}-{}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn settings_persist_but_the_token_does_not() {
        let directory = TempDir::new("state");
        let state = AppState::open(&directory.0).unwrap();
        let mut settings = state.settings().unwrap();
        settings.port = 5_001;
        state.update_settings(settings.clone()).unwrap();
        let token = state.lock().unwrap().token.to_hex();
        let written = fs::read_to_string(directory.0.join("settings.json")).unwrap();
        assert!(!written.contains(&token));
        drop(state);

        let state = AppState::open(&directory.0).unwrap();
        assert_eq!(state.settings().unwrap(), settings);
        assert_ne!(state.lock().unwrap().token.to_hex(), token);
        let renewed = state.lock().unwrap().token.to_hex();
        state.renew_token().unwrap();
        assert_ne!(state.lock().unwrap().token.to_hex(), renewed);
    }

    #[test]
    fn corrupt_settings_are_set_aside() {
        let directory = TempDir::new("corrupt");
        fs::write(directory.0.join("settings.json"), "{broken").unwrap();
        let state = AppState::open(&directory.0).unwrap();
        assert_eq!(state.settings().unwrap(), Settings::default());
        assert!(directory.0.join("settings.json.invalid").exists());
    }

    #[test]
    fn idle_state_offers_the_test_pad_and_hides_local_pairing() {
        let directory = TempDir::new("idle");
        let state = AppState::open(&directory.0).unwrap();
        let status = state.status().unwrap();
        assert_eq!(status.state, SessionState::Idle);
        assert_eq!(status.pads[0].id, BEEP_PAD_ID);
        state.stop().unwrap();
        state
            .update_settings(Settings {
                network: Network::Local,
                ..Settings::default()
            })
            .unwrap();
        assert!(state.pairing().unwrap().is_none());
    }

    #[test]
    #[ignore = "requires an audio output device"]
    fn session_streams_to_a_real_output() {
        let directory = TempDir::new("session");
        let state = AppState::open(&directory.0).unwrap();
        state
            .update_settings(Settings {
                network: Network::Local,
                port: 47_855,
                routing: RoutingChoice::LocalOnly,
                output: std::env::var("AVY_MIC_E2E_OUTPUT").ok(),
                ..Settings::default()
            })
            .unwrap();
        state.start().unwrap();
        assert!(matches!(state.start(), Err(DesktopError::AlreadyRunning)));
        assert_eq!(state.status().unwrap().state, SessionState::Waiting);

        let token = state.lock().unwrap().token.clone();
        let peer = "127.0.0.1:47855".parse().unwrap();
        let mut sender = StreamSender::connect(
            peer,
            token,
            Duration::from_secs(3),
            Duration::from_millis(200),
        )
        .unwrap();
        let mut next = Instant::now();
        for _ in 0..150 {
            sender.send_audio(0, &[1; 960]).unwrap();
            next += Duration::from_millis(10);
            thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        let status = state.status().unwrap();
        assert_eq!(status.state, SessionState::Streaming);
        let diagnostics = status.diagnostics.unwrap();
        assert!(diagnostics.audio_packets >= 140, "{diagnostics:?}");
        assert_eq!(diagnostics.lost_packets, 0);
        assert_eq!(diagnostics.rejected_packets, 0);
        assert!(diagnostics.latency_ms > 0.0);

        state.stop().unwrap();
        assert_eq!(state.status().unwrap().state, SessionState::Idle);
        state.start().unwrap();
        state.stop().unwrap();
    }
}
