//! Soundboard: independent sound effect playback, separate from voice processing.

#![deny(missing_docs)]

mod decode;

pub use decode::{MAX_SOUND_SECONDS, decode_sound};

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use thiserror::Error;

/// Destination routing for a sound playback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SoundDestination {
    /// Route to the virtual microphone output.
    VirtualMic,
    /// Route to local speakers/headphones.
    Local,
    /// Route to both virtual mic and local output.
    #[default]
    Both,
}

/// Trigger behavior for a sound pad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TriggerMode {
    /// Play once when triggered.
    #[default]
    OneShot,
    /// Play while the trigger is held; release stops playback.
    HoldToPlay,
    /// Loop until explicitly stopped.
    Looping,
}

/// A preloaded sound asset kept in memory (no disk I/O in the audio callback).
#[derive(Debug, Clone)]
pub struct Sound {
    /// Unique identifier.
    pub id: String,
    /// Human-readable label.
    pub label: String,
    /// Category (e.g. applause, laughter, gaming).
    pub category: String,
    /// Mono PCM f32 samples at `sample_rate`.
    pub samples: Vec<f32>,
    /// Sample rate in Hz.
    pub sample_rate: u32,
    /// Independent per-sound gain (1.0 = unity).
    pub volume: f32,
}

/// Errors returned by the soundboard.
#[derive(Debug, Error)]
pub enum SoundboardError {
    /// Sound or pad id not found.
    #[error("sound id not found: {0}")]
    SoundNotFound(String),
    /// Sound already registered.
    #[error("sound already registered: {0}")]
    SoundAlreadyExists(String),
    /// A sound file could not be read or decoded.
    #[error("cannot load sound `{path}`: {reason}")]
    Decode {
        /// Path of the rejected file.
        path: String,
        /// Human-readable cause.
        reason: String,
    },
}

/// Playback state for a single pad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadState {
    /// Not playing.
    Stopped,
    /// Playing.
    Playing,
}

/// A sound pad: trigger + playback cursor + state.
#[derive(Debug)]
pub struct SoundPad {
    /// Sound id this pad triggers.
    pub sound_id: String,
    /// Trigger behavior.
    pub mode: TriggerMode,
    /// Destination routing.
    pub destination: SoundDestination,
    /// Per-trigger gain multiplier (applied on top of sound volume).
    pub gain: f32,
    /// Current playback state.
    pub state: PadState,
    /// Sample cursor (frames).
    pub cursor: AtomicU64,
}

/// Result of mixing a block: per-destination output slices are filled.
pub struct SoundboardMix {
    /// Virtual microphone output (filled).
    pub virtual_mic: Vec<f32>,
    /// Local output (filled).
    pub local: Vec<f32>,
}

/// Soundboard engine: owns sounds and pads, mixes into independent destinations.
///
/// Soundboard audio is summed independently and never passes through voice
/// noise suppression or voice effects.
pub struct Soundboard {
    sounds: HashMap<String, Sound>,
    pads: HashMap<String, SoundPad>,
    /// Global soundboard volume (0.0..=1.0).
    global_volume: f32,
}

impl Soundboard {
    /// Create an empty soundboard.
    pub fn new() -> Self {
        Self {
            sounds: HashMap::new(),
            pads: HashMap::new(),
            global_volume: 1.0,
        }
    }

    /// Register a sound asset. Returns an error if the id already exists.
    pub fn register_sound(&mut self, sound: Sound) -> Result<(), SoundboardError> {
        if self.sounds.contains_key(&sound.id) {
            return Err(SoundboardError::SoundAlreadyExists(sound.id.clone()));
        }
        self.sounds.insert(sound.id.clone(), sound);
        Ok(())
    }

    /// Create a pad for a registered sound.
    pub fn add_pad(
        &mut self,
        pad_id: impl Into<String>,
        sound_id: &str,
    ) -> Result<(), SoundboardError> {
        if !self.sounds.contains_key(sound_id) {
            return Err(SoundboardError::SoundNotFound(sound_id.to_string()));
        }
        let pad_id = pad_id.into();
        if self.pads.contains_key(&pad_id) {
            return Err(SoundboardError::SoundAlreadyExists(pad_id));
        }
        self.pads.insert(
            pad_id.clone(),
            SoundPad {
                sound_id: sound_id.to_string(),
                mode: TriggerMode::default(),
                destination: SoundDestination::default(),
                gain: 1.0,
                state: PadState::Stopped,
                cursor: AtomicU64::new(0),
            },
        );
        Ok(())
    }

    /// Remove a pad together with its sound when no other pad uses it.
    pub fn remove_pad(&mut self, pad_id: &str) {
        if let Some(removed) = self.pads.remove(pad_id)
            && !self
                .pads
                .values()
                .any(|pad| pad.sound_id == removed.sound_id)
        {
            self.sounds.remove(&removed.sound_id);
        }
    }

    /// Set the trigger mode of a pad.
    pub fn set_mode(&mut self, pad_id: &str, mode: TriggerMode) -> Result<(), SoundboardError> {
        let pad = self
            .pads
            .get_mut(pad_id)
            .ok_or_else(|| SoundboardError::SoundNotFound(pad_id.to_string()))?;
        pad.mode = mode;
        Ok(())
    }

    /// Set the destination of a pad.
    pub fn set_destination(
        &mut self,
        pad_id: &str,
        dest: SoundDestination,
    ) -> Result<(), SoundboardError> {
        let pad = self
            .pads
            .get_mut(pad_id)
            .ok_or_else(|| SoundboardError::SoundNotFound(pad_id.to_string()))?;
        pad.destination = dest;
        Ok(())
    }

    /// Set the gain of a pad.
    pub fn set_gain(&mut self, pad_id: &str, gain: f32) -> Result<(), SoundboardError> {
        let pad = self
            .pads
            .get_mut(pad_id)
            .ok_or_else(|| SoundboardError::SoundNotFound(pad_id.to_string()))?;
        pad.gain = gain;
        Ok(())
    }

    /// Set global soundboard volume.
    pub fn set_global_volume(&mut self, volume: f32) {
        self.global_volume = volume.clamp(0.0, 1.0);
    }

    /// Start (or restart) playback of a pad.
    pub fn play(&mut self, pad_id: &str) -> Result<(), SoundboardError> {
        let pad = self
            .pads
            .get_mut(pad_id)
            .ok_or_else(|| SoundboardError::SoundNotFound(pad_id.to_string()))?;
        if !self.sounds.contains_key(&pad.sound_id) {
            return Err(SoundboardError::SoundNotFound(pad.sound_id.clone()));
        }
        pad.cursor.store(0, Ordering::Relaxed);
        pad.state = PadState::Playing;
        Ok(())
    }

    /// Stop playback of a pad.
    pub fn stop(&mut self, pad_id: &str) -> Result<(), SoundboardError> {
        let pad = self
            .pads
            .get_mut(pad_id)
            .ok_or_else(|| SoundboardError::SoundNotFound(pad_id.to_string()))?;
        pad.state = PadState::Stopped;
        pad.cursor.store(0, Ordering::Relaxed);
        Ok(())
    }

    /// Stop all playing pads.
    pub fn stop_all(&mut self) {
        for pad in self.pads.values_mut() {
            pad.state = PadState::Stopped;
            pad.cursor.store(0, Ordering::Relaxed);
        }
    }

    /// Release a pad's hold trigger (used for HoldToPlay when the trigger is released).
    pub fn release(&mut self, pad_id: &str) -> Result<(), SoundboardError> {
        let pad = self
            .pads
            .get_mut(pad_id)
            .ok_or_else(|| SoundboardError::SoundNotFound(pad_id.to_string()))?;
        if pad.mode == TriggerMode::HoldToPlay && pad.state == PadState::Playing {
            pad.state = PadState::Stopped;
            pad.cursor.store(0, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Mix one block of playing sounds into per-destination outputs.
    ///
    /// `block_frames` must match the engine block size. Outputs are zeroed and
    /// summed; clipping is not applied here (the mixer/limiter owns headroom).
    pub fn mix_block(&mut self, block_frames: usize) -> SoundboardMix {
        let mut virtual_mic = vec![0.0f32; block_frames];
        let mut local = vec![0.0f32; block_frames];

        for pad in self.pads.values_mut() {
            if pad.state != PadState::Playing {
                continue;
            }
            let sound = match self.sounds.get(&pad.sound_id) {
                Some(s) => s,
                None => continue,
            };
            let total_gain = sound.volume * pad.gain * self.global_volume;
            let total_gain = total_gain.clamp(0.0, 2.0);
            let route_virtual = matches!(
                pad.destination,
                SoundDestination::VirtualMic | SoundDestination::Both
            );
            let route_local = matches!(
                pad.destination,
                SoundDestination::Local | SoundDestination::Both
            );
            let mut cursor = pad.cursor.load(Ordering::Relaxed) as usize;
            for frame in 0..block_frames {
                if cursor >= sound.samples.len() {
                    cursor = 0;
                    if pad.mode != TriggerMode::Looping || sound.samples.is_empty() {
                        pad.state = PadState::Stopped;
                        break;
                    }
                }
                let sample = sound.samples[cursor] * total_gain;
                if route_virtual {
                    virtual_mic[frame] += sample;
                }
                if route_local {
                    local[frame] += sample;
                }
                cursor += 1;
            }
            pad.cursor.store(cursor as u64, Ordering::Relaxed);
        }

        SoundboardMix { virtual_mic, local }
    }

    /// Number of registered sounds.
    pub fn sound_count(&self) -> usize {
        self.sounds.len()
    }

    /// Number of pads.
    pub fn pad_count(&self) -> usize {
        self.pads.len()
    }

    /// Whether any pad is currently playing.
    pub fn is_any_playing(&self) -> bool {
        self.pads.values().any(|p| p.state == PadState::Playing)
    }
}

impl Default for Soundboard {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(samples: usize) -> Vec<f32> {
        (0..samples).map(|i| (i as f32 * 0.1).sin() * 0.5).collect()
    }

    #[test]
    fn register_and_play_one_shot() {
        let mut sb = Soundboard::new();
        sb.register_sound(Sound {
            id: "beep".into(),
            label: "Beep".into(),
            category: "test".into(),
            samples: tone(100),
            sample_rate: 48000,
            volume: 1.0,
        })
        .unwrap();
        sb.add_pad("pad1", "beep").unwrap();
        sb.play("pad1").unwrap();

        let mix = sb.mix_block(50);
        assert_eq!(mix.virtual_mic.len(), 50);
        assert!(mix.virtual_mic.iter().any(|&s| s != 0.0));
        assert_eq!(sb.pad_count(), 1);
    }

    #[test]
    fn stop_silences_pad() {
        let mut sb = Soundboard::new();
        sb.register_sound(Sound {
            id: "beep".into(),
            label: "Beep".into(),
            category: "test".into(),
            samples: tone(1000),
            sample_rate: 48000,
            volume: 1.0,
        })
        .unwrap();
        sb.add_pad("pad1", "beep").unwrap();
        sb.play("pad1").unwrap();
        sb.stop("pad1").unwrap();

        let mix = sb.mix_block(50);
        assert!(mix.virtual_mic.iter().all(|&s| s == 0.0));
        assert!(mix.local.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn routing_separates_destinations() {
        let mut sb = Soundboard::new();
        sb.register_sound(Sound {
            id: "beep".into(),
            label: "Beep".into(),
            category: "test".into(),
            samples: tone(200),
            sample_rate: 48000,
            volume: 1.0,
        })
        .unwrap();
        sb.add_pad("vm", "beep").unwrap();
        sb.pads.get_mut("vm").unwrap().destination = SoundDestination::VirtualMic;
        sb.add_pad("loc", "beep").unwrap();
        sb.pads.get_mut("loc").unwrap().destination = SoundDestination::Local;
        sb.play("vm").unwrap();
        sb.play("loc").unwrap();

        let mix = sb.mix_block(50);
        assert!(mix.virtual_mic.iter().any(|&s| s != 0.0));
        assert!(mix.local.iter().any(|&s| s != 0.0));
    }

    #[test]
    fn looping_pads_have_no_gap_and_removed_pads_are_silent() {
        let mut sb = Soundboard::new();
        sb.register_sound(Sound {
            id: "dc".into(),
            label: "DC".into(),
            category: "test".into(),
            samples: vec![0.5; 7],
            sample_rate: 48000,
            volume: 1.0,
        })
        .unwrap();
        sb.add_pad("loop", "dc").unwrap();
        sb.set_mode("loop", TriggerMode::Looping).unwrap();
        sb.play("loop").unwrap();
        for _ in 0..3 {
            assert!(sb.mix_block(50).local.iter().all(|&s| s == 0.5));
        }
        sb.remove_pad("loop");
        assert_eq!((sb.pad_count(), sb.sound_count()), (0, 0));
        assert!(sb.mix_block(50).local.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn sound_not_found_errors() {
        let mut sb = Soundboard::new();
        assert!(sb.add_pad("p", "missing").is_err());
        assert!(sb.play("p").is_err());
        assert!(sb.stop("p").is_err());
    }
}
