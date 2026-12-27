//! Offline voice processing for listening comparisons.

use std::io::Write;
use std::path::PathBuf;

use avy_mic_protocol::SAMPLE_RATE_HZ;
use avy_mic_soundboard::decode_sound;
use avy_mic_voice::{FRAMES, VoiceProcessor};
use clap::Args;

use crate::stream::VoiceArgs;

/// Run an audio file through the voice chain.
#[derive(Args)]
pub struct ProcessArgs {
    /// Input file (WAV, MP3, FLAC, Ogg Vorbis or AAC)
    #[arg(long)]
    input: PathBuf,
    /// Output WAV file; overwritten when it exists
    #[arg(long)]
    output: PathBuf,
    #[command(flatten)]
    voice: VoiceArgs,
}

pub fn run(args: ProcessArgs) -> Result<(), Box<dyn std::error::Error>> {
    let input = decode_sound(&args.input, SAMPLE_RATE_HZ)?;
    let mut processor = VoiceProcessor::new(args.voice.settings());
    let started = std::time::Instant::now();
    let mut samples = Vec::with_capacity(input.len() + FRAMES);
    for chunk in input.chunks(FRAMES) {
        let mut block = [0.0; FRAMES];
        block[..chunk.len()].copy_from_slice(chunk);
        processor.process(&mut block);
        samples.extend(block);
    }
    let blocks = samples.len() / FRAMES;
    println!(
        "processed {blocks} blocks, {:.3} ms per 10 ms block",
        started.elapsed().as_secs_f64() * 1_000.0 / blocks.max(1) as f64
    );
    write_wav(&args.output, &samples)?;
    Ok(())
}

/// Writes mono 16-bit PCM at the engine rate.
fn write_wav(path: &PathBuf, samples: &[f32]) -> std::io::Result<()> {
    let data_len = u32::try_from(samples.len() * 2).map_err(std::io::Error::other)?;
    let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
    file.write_all(b"RIFF")?;
    file.write_all(&(36 + data_len).to_le_bytes())?;
    file.write_all(b"WAVEfmt ")?;
    file.write_all(&16_u32.to_le_bytes())?;
    file.write_all(&1_u16.to_le_bytes())?;
    file.write_all(&1_u16.to_le_bytes())?;
    file.write_all(&SAMPLE_RATE_HZ.to_le_bytes())?;
    file.write_all(&(SAMPLE_RATE_HZ * 2).to_le_bytes())?;
    file.write_all(&2_u16.to_le_bytes())?;
    file.write_all(&16_u16.to_le_bytes())?;
    file.write_all(b"data")?;
    file.write_all(&data_len.to_le_bytes())?;
    for sample in samples {
        file.write_all(&((sample.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes())?;
    }
    file.flush()
}
