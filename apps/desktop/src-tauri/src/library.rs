//! Persistent soundboard: imported audio files and their pad settings.

use std::fs;
use std::path::{Path, PathBuf};

use avy_mic_host::{PadConfig, SoundboardHandle};
use avy_mic_protocol::SessionToken;
use serde::{Deserialize, Serialize};

use crate::error::DesktopError;
use crate::storage;

/// Pad labels are truncated so they fit into the message sent to the phone.
const MAX_LABEL_CHARS: usize = 40;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    id: String,
    label: String,
    gain: f32,
    looping: bool,
    /// File name inside the library directory.
    file: String,
}

impl Entry {
    fn pad(&self) -> PadConfig {
        PadConfig {
            id: self.id.clone(),
            label: self.label.clone(),
            gain: self.gain,
            looping: self.looping,
        }
    }
}

pub(crate) struct Library {
    directory: PathBuf,
    entries: Vec<Entry>,
    soundboard: SoundboardHandle,
}

impl Library {
    /// Loads all pads. Files that disappeared are skipped but stay listed on
    /// disk, so a temporarily unavailable directory loses nothing.
    pub(crate) fn open(directory: PathBuf) -> Result<Self, DesktopError> {
        let soundboard = SoundboardHandle::with_beep()?;
        let entries: Vec<Entry> = storage::load(&directory.join("library.json"));
        for entry in &entries {
            if let Err(error) = soundboard.add_file(entry.pad(), &directory.join(&entry.file)) {
                eprintln!("warning: pad `{}` is unavailable: {error}", entry.label);
            }
        }
        Ok(Self {
            directory,
            entries,
            soundboard,
        })
    }

    pub(crate) fn soundboard(&self) -> &SoundboardHandle {
        &self.soundboard
    }

    /// Copies an audio file into the library and creates a pad for it.
    pub(crate) fn import(&mut self, source: &Path) -> Result<(), DesktopError> {
        let id = SessionToken::generate()?.to_hex()[..16].to_owned();
        let label = source.file_stem().map_or_else(
            || "Sound".to_owned(),
            |stem| {
                stem.to_string_lossy()
                    .chars()
                    .take(MAX_LABEL_CHARS)
                    .collect()
            },
        );
        let file = match source.extension() {
            Some(extension) => format!("{id}.{}", extension.to_string_lossy()),
            None => id.clone(),
        };
        let entry = Entry {
            id,
            label,
            gain: 1.0,
            looping: false,
            file,
        };
        // Decoding first keeps unsupported files out of the library.
        self.soundboard.add_file(entry.pad(), source)?;
        let stored = fs::create_dir_all(&self.directory)
            .and_then(|()| fs::copy(source, self.directory.join(&entry.file)));
        if let Err(error) = stored {
            self.soundboard.remove(&entry.id)?;
            return Err(error.into());
        }
        self.entries.push(entry);
        self.save()
    }

    pub(crate) fn update(&mut self, pad: PadConfig) -> Result<(), DesktopError> {
        let entry = self
            .entries
            .iter_mut()
            .find(|entry| entry.id == pad.id)
            .ok_or_else(|| DesktopError::UnknownPad(pad.id.clone()))?;
        let label: String = pad.label.trim().chars().take(MAX_LABEL_CHARS).collect();
        if label.is_empty() {
            return Err(DesktopError::Invalid("the pad needs a name"));
        }
        entry.label = label;
        entry.gain = pad.gain;
        entry.looping = pad.looping;
        self.soundboard.update(entry.pad())?;
        self.save()
    }

    /// Removes a pad together with the imported copy of its file.
    pub(crate) fn remove(&mut self, id: &str) -> Result<(), DesktopError> {
        let index = self
            .entries
            .iter()
            .position(|entry| entry.id == id)
            .ok_or_else(|| DesktopError::UnknownPad(id.to_owned()))?;
        let entry = self.entries.remove(index);
        self.soundboard.remove(id)?;
        self.save()?;
        match fs::remove_file(self.directory.join(entry.file)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    fn save(&self) -> Result<(), DesktopError> {
        storage::save(&self.directory.join("library.json"), &self.entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal 16-bit mono WAV file.
    fn wav(samples: u32) -> Vec<u8> {
        let bytes = samples * 2;
        let mut data = b"RIFF".to_vec();
        data.extend((36 + bytes).to_le_bytes());
        data.extend(b"WAVEfmt ");
        data.extend(16_u32.to_le_bytes());
        data.extend([1, 0, 1, 0]);
        data.extend(48_000_u32.to_le_bytes());
        data.extend(96_000_u32.to_le_bytes());
        data.extend([2, 0, 16, 0]);
        data.extend(b"data");
        data.extend(bytes.to_le_bytes());
        data.extend(std::iter::repeat_n([0, 32], samples as usize).flatten());
        data
    }

    #[test]
    fn imported_pads_survive_a_restart_until_removed() {
        let root = std::env::temp_dir().join(format!("avy-mic-library-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("Air horn.wav");
        fs::write(&source, wav(4_800)).unwrap();
        let directory = root.join("sounds");

        let mut library = Library::open(directory.clone()).unwrap();
        library.import(&source).unwrap();
        fs::remove_file(&source).unwrap();
        let mut pad = library.soundboard().pads().remove(1);
        assert_eq!(pad.label, "Air horn");
        pad.label = " Horn ".to_owned();
        pad.looping = true;
        library.update(pad.clone()).unwrap();

        let mut library = Library::open(directory.clone()).unwrap();
        let restored = library.soundboard().pads().remove(1);
        assert_eq!((restored.label.as_str(), restored.looping), ("Horn", true));
        library.soundboard().play(&restored.id).unwrap();
        library.remove(&restored.id).unwrap();
        assert_eq!(library.soundboard().pads().len(), 1);
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);

        fs::write(&source, b"not audio").unwrap();
        assert!(library.import(&source).is_err());
        assert!(library.update(pad).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
