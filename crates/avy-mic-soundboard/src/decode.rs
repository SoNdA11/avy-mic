//! Sound file decoding into engine-ready mono samples.

use std::fs::File;
use std::path::Path;

use avy_mic_audio::resample;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::probe::Hint;

use crate::SoundboardError;

/// Longest sound accepted, which bounds memory to about 58 MB per pad.
pub const MAX_SOUND_SECONDS: usize = 300;

/// Decodes a WAV, MP3, FLAC, Ogg Vorbis or AAC file to mono `f32` samples at
/// `sample_rate`. Files longer than [`MAX_SOUND_SECONDS`] are rejected.
///
/// # Errors
/// Returns [`SoundboardError::Decode`] when the file cannot be read, has no
/// supported audio track, contains no audio or is too long.
pub fn decode_sound(path: &Path, sample_rate: u32) -> Result<Vec<f32>, SoundboardError> {
    let fail = |reason: String| SoundboardError::Decode {
        path: path.display().to_string(),
        reason,
    };
    let file = File::open(path).map_err(|error| fail(error.to_string()))?;
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|value| value.to_str()) {
        hint.with_extension(extension);
    }
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut format = symphonia::default::get_probe()
        .format(&hint, stream, &Default::default(), &Default::default())
        .map_err(|error| fail(error.to_string()))?
        .format;
    let track = format
        .tracks()
        .iter()
        .find(|track| track.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| fail("no supported audio track".to_owned()))?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|error| fail(error.to_string()))?;

    let mut mono = Vec::new();
    let mut source_rate = 0;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) if packet.track_id() == track_id => packet,
            Ok(_) => continue,
            Err(Error::IoError(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(error) => return Err(fail(error.to_string())),
        };
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            // A damaged frame is skipped, as media players do.
            Err(Error::DecodeError(_)) => continue,
            Err(error) => return Err(fail(error.to_string())),
        };
        let spec = *decoded.spec();
        source_rate = spec.rate;
        let channels = spec.channels.count().max(1);
        let mut samples = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        samples.copy_interleaved_ref(decoded);
        mono.extend(samples.samples().chunks_exact(channels).map(|frame| {
            let sum: f32 = frame.iter().filter(|sample| sample.is_finite()).sum();
            sum / channels as f32
        }));
        if mono.len() > MAX_SOUND_SECONDS * source_rate as usize {
            return Err(fail(format!("longer than {MAX_SOUND_SECONDS} seconds")));
        }
    }
    if mono.is_empty() {
        return Err(fail("the file contains no audio".to_owned()));
    }
    Ok(resample(&mono, source_rate, sample_rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal 16-bit PCM WAV file.
    fn wav(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let mut bytes = b"RIFF".to_vec();
        bytes.extend((36 + data_len).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16_u32.to_le_bytes());
        bytes.extend(1_u16.to_le_bytes());
        bytes.extend(channels.to_le_bytes());
        bytes.extend(rate.to_le_bytes());
        bytes.extend((rate * u32::from(channels) * 2).to_le_bytes());
        bytes.extend((channels * 2).to_le_bytes());
        bytes.extend(16_u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(data_len.to_le_bytes());
        bytes.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
        bytes
    }

    fn decode_bytes(name: &str, bytes: &[u8]) -> Result<Vec<f32>, SoundboardError> {
        let path = std::env::temp_dir().join(format!("avy-mic-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let result = decode_sound(&path, 48_000);
        std::fs::remove_file(&path).unwrap();
        result
    }

    #[test]
    fn decodes_downmixes_and_resamples_wav() {
        // Left is 0.5 and right is 0.0, so mono is 0.25.
        let samples: Vec<i16> = (0..24_000).flat_map(|_| [16_384, 0]).collect();
        let mono = decode_bytes("stereo.wav", &wav(24_000, 2, &samples)).unwrap();
        assert_eq!(mono.len(), 48_000);
        assert!((mono[24_000] - 0.25).abs() < 1e-3);
    }

    #[test]
    fn rejects_missing_empty_and_foreign_files() {
        assert!(decode_sound(Path::new("/nonexistent.wav"), 48_000).is_err());
        assert!(decode_bytes("empty.wav", &wav(48_000, 1, &[])).is_err());
        assert!(decode_bytes("text.mp3", b"this is not audio").is_err());
    }
}
