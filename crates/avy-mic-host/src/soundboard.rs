//! Shared soundboard for remote control messages, the UI and the session.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use avy_mic_protocol::{
    ControlAction, ControlMessage, FRAMES_PER_BLOCK, MAX_PAD_ID_LEN, PadInfo, SAMPLE_RATE_HZ,
};
use avy_mic_soundboard::{Sound, Soundboard, SoundboardMix, TriggerMode, decode_sound};

use crate::error::HostError;

/// Identifier of the built-in test pad.
pub const BEEP_PAD_ID: &str = "beep";

/// Definition of one soundboard pad.
#[derive(Debug, Clone, PartialEq)]
pub struct PadConfig {
    /// Stable identifier, at most 64 bytes.
    pub id: String,
    /// Label shown in the desktop and Android applications.
    pub label: String,
    /// Linear gain between 0 and 2.
    pub gain: f32,
    /// Whether playback repeats until stopped.
    pub looping: bool,
}

struct State {
    board: Soundboard,
    pads: Vec<PadConfig>,
    revision: u64,
}

/// Thread-safe handle to a soundboard that outlives individual sessions.
#[derive(Clone)]
pub struct SoundboardHandle {
    inner: Arc<Mutex<State>>,
}

impl SoundboardHandle {
    /// Creates an empty soundboard.
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(State {
                board: Soundboard::new(),
                pads: Vec::new(),
                revision: 0,
            })),
        }
    }

    /// Creates a soundboard with only the built-in test tone.
    ///
    /// # Errors
    /// Propagates [`Self::add_samples`] errors.
    pub fn with_beep() -> Result<Self, HostError> {
        let handle = Self::new();
        handle.add_beep()?;
        Ok(handle)
    }

    /// Adds the built-in test tone pad.
    ///
    /// # Errors
    /// Propagates [`Self::add_samples`] errors.
    pub fn add_beep(&self) -> Result<(), HostError> {
        let frames = SAMPLE_RATE_HZ as usize / 4;
        let fade = 480.0;
        let samples = (0..frames)
            .map(|index| {
                let phase = std::f32::consts::TAU * 880.0 * index as f32 / SAMPLE_RATE_HZ as f32;
                let edge = index.min(frames - 1 - index) as f32;
                phase.sin() * 0.3 * (edge / fade).min(1.0)
            })
            .collect();
        self.add_samples(
            PadConfig {
                id: BEEP_PAD_ID.to_owned(),
                label: "Beep".to_owned(),
                gain: 1.0,
                looping: false,
            },
            samples,
        )
    }

    /// Decodes an audio file and adds it as a pad.
    ///
    /// # Errors
    /// Returns [`HostError::Soundboard`] when the file cannot be decoded and
    /// the errors of [`Self::add_samples`].
    pub fn add_file(&self, pad: PadConfig, path: &Path) -> Result<(), HostError> {
        let samples = decode_sound(path, SAMPLE_RATE_HZ)?;
        self.add_samples(pad, samples)
    }

    /// Adds a pad for mono samples at the engine rate.
    ///
    /// # Errors
    /// Returns [`HostError::InvalidConfig`] for an unusable identifier and
    /// [`HostError::Soundboard`] when it is already taken.
    pub fn add_samples(&self, pad: PadConfig, samples: Vec<f32>) -> Result<(), HostError> {
        if pad.id.is_empty() || pad.id.len() > MAX_PAD_ID_LEN {
            return Err(HostError::InvalidConfig(format!(
                "pad id must have 1 to {MAX_PAD_ID_LEN} bytes"
            )));
        }
        let mut state = self.lock()?;
        state.board.register_sound(Sound {
            id: pad.id.clone(),
            label: pad.label.clone(),
            category: String::new(),
            samples,
            sample_rate: SAMPLE_RATE_HZ,
            volume: 1.0,
        })?;
        state.board.add_pad(pad.id.clone(), &pad.id)?;
        Self::apply(&mut state.board, &pad)?;
        state.pads.push(pad);
        state.revision += 1;
        Ok(())
    }

    /// Updates label, gain and loop mode of an existing pad.
    ///
    /// # Errors
    /// Returns [`HostError::Soundboard`] when the pad is unknown.
    pub fn update(&self, pad: PadConfig) -> Result<(), HostError> {
        let mut state = self.lock()?;
        Self::apply(&mut state.board, &pad)?;
        if let Some(existing) = state.pads.iter_mut().find(|item| item.id == pad.id) {
            *existing = pad;
        }
        state.revision += 1;
        Ok(())
    }

    fn apply(board: &mut Soundboard, pad: &PadConfig) -> Result<(), HostError> {
        let gain = if pad.gain.is_finite() { pad.gain } else { 1.0 };
        board.set_gain(&pad.id, gain.clamp(0.0, 2.0))?;
        board.set_mode(
            &pad.id,
            if pad.looping {
                TriggerMode::Looping
            } else {
                TriggerMode::OneShot
            },
        )?;
        Ok(())
    }

    /// Removes a pad and releases its samples.
    ///
    /// # Errors
    /// Returns [`HostError::SoundboardPoisoned`] when the state is unusable.
    pub fn remove(&self, pad_id: &str) -> Result<(), HostError> {
        let mut state = self.lock()?;
        state.board.remove_pad(pad_id);
        state.pads.retain(|pad| pad.id != pad_id);
        state.revision += 1;
        Ok(())
    }

    /// Returns all pads in insertion order.
    pub fn pads(&self) -> Vec<PadConfig> {
        self.lock()
            .map(|state| state.pads.clone())
            .unwrap_or_default()
    }

    /// Starts playback of a pad.
    ///
    /// # Errors
    /// Returns [`HostError::SoundboardPoisoned`] or [`HostError::Soundboard`]
    /// when the pad is unknown.
    pub fn play(&self, pad_id: &str) -> Result<(), HostError> {
        Ok(self.lock()?.board.play(pad_id)?)
    }

    /// Stops playback of a pad.
    ///
    /// # Errors
    /// Returns [`HostError::SoundboardPoisoned`] or [`HostError::Soundboard`]
    /// when the pad is unknown.
    pub fn stop(&self, pad_id: &str) -> Result<(), HostError> {
        Ok(self.lock()?.board.stop(pad_id)?)
    }

    /// Stops all pads. A poisoned state is ignored because it is silent anyway.
    pub fn stop_all(&self) {
        if let Ok(mut state) = self.lock() {
            state.board.stop_all();
        }
    }

    /// Executes a remote control message; unknown pads are ignored because the
    /// client may hold an outdated list.
    pub(crate) fn execute(&self, message: &ControlMessage) {
        let _ = match message.action {
            ControlAction::Play => self.play(&message.pad_id),
            ControlAction::Stop => self.stop(&message.pad_id),
            ControlAction::StopAll => {
                self.stop_all();
                Ok(())
            }
        };
    }

    pub(crate) fn is_playing(&self) -> bool {
        self.lock().is_ok_and(|state| state.board.is_any_playing())
    }

    /// Returns the advertised pads when the revision differs from `known`.
    pub(crate) fn changes_since(&self, known: Option<u64>) -> Option<(u64, Vec<PadInfo>)> {
        let state = self.lock().ok()?;
        (known != Some(state.revision)).then(|| {
            let pads = state.pads.iter().map(|pad| PadInfo {
                id: pad.id.clone(),
                label: pad.label.clone(),
            });
            (state.revision, pads.collect())
        })
    }

    pub(crate) fn mix_block(&self) -> SoundboardMix {
        match self.lock() {
            Ok(mut state) => state.board.mix_block(FRAMES_PER_BLOCK),
            Err(_) => SoundboardMix {
                virtual_mic: vec![0.0; FRAMES_PER_BLOCK],
                local: vec![0.0; FRAMES_PER_BLOCK],
            },
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, HostError> {
        self.inner.lock().map_err(|_| HostError::SoundboardPoisoned)
    }
}

impl Default for SoundboardHandle {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_can_be_added_updated_played_and_removed() {
        let handle = SoundboardHandle::with_beep().unwrap();
        let (revision, pads) = handle.changes_since(None).unwrap();
        assert_eq!(pads[0].id, BEEP_PAD_ID);
        assert!(handle.changes_since(Some(revision)).is_none());

        handle.play(BEEP_PAD_ID).unwrap();
        assert!(handle.is_playing());
        handle.mix_block();
        let mix = handle.mix_block();
        assert!(mix.virtual_mic.iter().any(|s| s.abs() > 0.2));
        assert_eq!(mix.virtual_mic, mix.local);

        let mut pad = handle.pads().remove(0);
        pad.label = "Renamed".to_owned();
        pad.gain = 0.0;
        handle.update(pad).unwrap();
        assert!(handle.mix_block().local.iter().all(|&s| s == 0.0));
        let (_, pads) = handle.changes_since(Some(revision)).unwrap();
        assert_eq!(pads[0].label, "Renamed");

        handle.remove(BEEP_PAD_ID).unwrap();
        assert!(handle.pads().is_empty());
        assert!(!handle.is_playing());
        assert!(handle.play(BEEP_PAD_ID).is_err());
    }

    #[test]
    fn invalid_and_duplicate_ids_are_rejected() {
        let handle = SoundboardHandle::with_beep().unwrap();
        assert!(handle.add_beep().is_err());
        let pad = PadConfig {
            id: "x".repeat(MAX_PAD_ID_LEN + 1),
            label: String::new(),
            gain: 1.0,
            looping: false,
        };
        assert!(handle.add_samples(pad, vec![0.0]).is_err());
        assert_eq!(handle.pads().len(), 1);
    }
}
