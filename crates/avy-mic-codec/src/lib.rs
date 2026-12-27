//! Audio block codecs for protocol payloads.
//!
//! Opus runs with fixed 10 ms mono frames and in-band forward error
//! correction (FEC): each packet can carry a low-bitrate copy of the previous
//! one, so a single lost packet is reconstructed instead of guessed.

#![deny(missing_docs)]

use avy_mic_protocol::{
    CODEC_OPUS, CODEC_PCM16, FRAMES_PER_BLOCK, PCM_BLOCK_BYTES, decode_pcm16, encode_pcm16,
};
use opusic_c::{
    Application, Bitrate, Channels, Decoder, Encoder, ErrorCode, InbandFec, SampleRate, Signal,
};
use thiserror::Error;

/// One mono engine block.
pub type Block = [f32; FRAMES_PER_BLOCK];

/// Default Opus bitrate in bits per second.
pub const DEFAULT_OPUS_BITRATE: u32 = 48_000;
/// Loss assumed by the encoder before the receiver reports real loss, so FEC
/// is active from the first packet.
pub const MIN_EXPECTED_LOSS_PERCENT: u8 = 10;

const MAX_OPUS_PACKET: usize = 500;
const PCM_CONCEALMENT_DECAY: f32 = 0.5;

/// Errors returned by the codecs.
#[derive(Debug, Error)]
pub enum CodecError {
    /// The codec identifier is not supported.
    #[error("unsupported codec identifier {0}")]
    UnsupportedCodec(u8),
    /// A payload does not contain exactly one engine block.
    #[error("invalid audio payload")]
    InvalidPayload,
    /// libopus reported an error.
    #[error("opus error: {0}")]
    Opus(&'static str),
}

impl From<ErrorCode> for CodecError {
    fn from(error: ErrorCode) -> Self {
        Self::Opus(error.message())
    }
}

/// Codec used by an [`AudioEncoder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Codec {
    /// Uncompressed 16-bit PCM (768 kbit/s).
    Pcm16,
    /// Opus with in-band FEC.
    #[default]
    Opus,
}

/// Stateful encoder for consecutive blocks.
pub struct AudioEncoder {
    opus: Option<Encoder>,
}

impl AudioEncoder {
    /// Creates an encoder; `opus_bitrate` is ignored for PCM.
    ///
    /// # Errors
    /// Returns [`CodecError::Opus`] when libopus rejects the configuration.
    pub fn new(codec: Codec, opus_bitrate: u32) -> Result<Self, CodecError> {
        let opus = match codec {
            Codec::Pcm16 => None,
            Codec::Opus => {
                let mut encoder =
                    Encoder::new(Channels::Mono, SampleRate::Hz48000, Application::Voip)?;
                encoder.set_bitrate(Bitrate::Value(opus_bitrate))?;
                encoder.set_signal(Signal::Voice)?;
                encoder.set_inband_fec(InbandFec::Mode1)?;
                encoder.set_packet_loss(MIN_EXPECTED_LOSS_PERCENT)?;
                Some(encoder)
            }
        };
        Ok(Self { opus })
    }

    /// Protocol codec identifier of the produced payloads.
    pub fn codec_id(&self) -> u8 {
        if self.opus.is_some() {
            CODEC_OPUS
        } else {
            CODEC_PCM16
        }
    }

    /// Adapts the FEC strength to the loss reported by the receiver.
    ///
    /// # Errors
    /// Returns [`CodecError::Opus`] when libopus rejects the value.
    pub fn set_expected_loss(&mut self, percent: u8) -> Result<(), CodecError> {
        if let Some(encoder) = &mut self.opus {
            encoder.set_packet_loss(percent.clamp(MIN_EXPECTED_LOSS_PERCENT, 50))?;
        }
        Ok(())
    }

    /// Encodes the next block.
    ///
    /// # Errors
    /// Returns [`CodecError::Opus`] when libopus fails.
    pub fn encode(&mut self, block: &Block) -> Result<Vec<u8>, CodecError> {
        let Some(encoder) = &mut self.opus else {
            return Ok(encode_pcm16(block).to_vec());
        };
        let mut packet = vec![0_u8; MAX_OPUS_PACKET];
        let len = encoder.encode_float_to_slice(block, &mut packet)?;
        packet.truncate(len);
        Ok(packet)
    }
}

/// Stateful decoder that also conceals missing blocks.
pub struct AudioDecoder {
    opus: Decoder,
    last_codec: u8,
    last_block: Block,
}

impl AudioDecoder {
    /// Creates a decoder that accepts every supported codec.
    ///
    /// # Errors
    /// Returns [`CodecError::Opus`] when libopus cannot be initialized.
    pub fn new() -> Result<Self, CodecError> {
        Ok(Self {
            opus: Decoder::new(Channels::Mono, SampleRate::Hz48000)?,
            last_codec: CODEC_PCM16,
            last_block: [0.0; FRAMES_PER_BLOCK],
        })
    }

    /// Forgets all signal history before an unrelated stream starts.
    ///
    /// # Errors
    /// Returns [`CodecError::Opus`] when libopus fails.
    pub fn reset(&mut self) -> Result<(), CodecError> {
        self.last_block.fill(0.0);
        self.opus.reset()?;
        Ok(())
    }

    /// Decodes the next block of the stream.
    ///
    /// # Errors
    /// Returns [`CodecError::UnsupportedCodec`] or
    /// [`CodecError::InvalidPayload`] for payloads the peer should not send and
    /// [`CodecError::Opus`] for corrupt Opus data.
    pub fn decode(&mut self, codec: u8, payload: &[u8]) -> Result<Block, CodecError> {
        let block = match codec {
            CODEC_PCM16 => {
                let bytes: &[u8; PCM_BLOCK_BYTES] =
                    payload.try_into().map_err(|_| CodecError::InvalidPayload)?;
                decode_pcm16(bytes)
            }
            CODEC_OPUS => {
                if payload.is_empty() {
                    return Err(CodecError::InvalidPayload);
                }
                self.decode_opus(payload, false)?
            }
            other => return Err(CodecError::UnsupportedCodec(other)),
        };
        self.last_codec = codec;
        self.last_block = block;
        Ok(block)
    }

    /// Produces a replacement for one missing block.
    ///
    /// When `next` holds the packet that follows the missing one and it is
    /// Opus, its embedded FEC data is used. Otherwise the signal is
    /// extrapolated and fades out over repeated calls.
    pub fn conceal(&mut self, next: Option<(u8, &[u8])>) -> Block {
        let opus = match next {
            Some((CODEC_OPUS, payload)) if !payload.is_empty() => {
                self.decode_opus(payload, true).ok()
            }
            _ if self.last_codec == CODEC_OPUS => self.decode_opus(&[], false).ok(),
            _ => None,
        };
        let block = opus.unwrap_or_else(|| self.last_block.map(|s| s * PCM_CONCEALMENT_DECAY));
        self.last_block = block;
        block
    }

    fn decode_opus(&mut self, payload: &[u8], fec: bool) -> Result<Block, CodecError> {
        let mut block = [0.0; FRAMES_PER_BLOCK];
        let frames = self.opus.decode_float_to_slice(payload, &mut block, fec)?;
        if frames != FRAMES_PER_BLOCK {
            return Err(CodecError::InvalidPayload);
        }
        Ok(block)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WARMUP: usize = 20;

    /// Amplitude-modulated harmonic signal that resembles a sustained vowel.
    fn voice(block: usize) -> Block {
        std::array::from_fn(|frame| {
            let t = (block * FRAMES_PER_BLOCK + frame) as f32 / 48_000.0;
            let phase = std::f32::consts::TAU * t;
            let pitch = 140.0 + 15.0 * (phase * 3.0).sin() / 3.0;
            let envelope = 0.6 + 0.4 * (phase * 4.0).sin();
            (1..=8)
                .map(|h| (phase * pitch * h as f32).sin() / h as f32)
                .sum::<f32>()
                * 0.15
                * envelope
        })
    }

    fn rms(block: &[f32]) -> f32 {
        (block.iter().map(|s| s * s).sum::<f32>() / block.len() as f32).sqrt()
    }

    fn encode_stream(blocks: usize) -> Vec<Vec<u8>> {
        let mut encoder = AudioEncoder::new(Codec::Opus, DEFAULT_OPUS_BITRATE).unwrap();
        (0..blocks)
            .map(|index| encoder.encode(&voice(index)).unwrap())
            .collect()
    }

    /// Decodes the stream with one packet missing and returns the error RMS of
    /// the replaced block relative to a loss-free decode.
    fn replacement_error(packets: &[Vec<u8>], missing: usize, use_fec: bool) -> f32 {
        let mut clean = AudioDecoder::new().unwrap();
        let mut lossy = AudioDecoder::new().unwrap();
        for packet in &packets[..missing] {
            clean.decode(CODEC_OPUS, packet).unwrap();
            lossy.decode(CODEC_OPUS, packet).unwrap();
        }
        let expected = clean.decode(CODEC_OPUS, &packets[missing]).unwrap();
        let next = use_fec.then(|| (CODEC_OPUS, packets[missing + 1].as_slice()));
        let actual = lossy.conceal(next);
        let error: Vec<f32> = expected.iter().zip(actual).map(|(a, b)| a - b).collect();
        rms(&error) / rms(&expected)
    }

    #[test]
    fn opus_preserves_level_and_is_much_smaller_than_pcm() {
        let packets = encode_stream(100);
        let bytes: usize = packets.iter().map(Vec::len).sum();
        assert!(bytes / packets.len() < PCM_BLOCK_BYTES / 10);
        // Compared over the whole stream because the codec delays the signal.
        let mut decoder = AudioDecoder::new().unwrap();
        let (mut decoded, mut original) = (Vec::new(), Vec::new());
        for (index, packet) in packets.iter().enumerate() {
            let block = decoder.decode(CODEC_OPUS, packet).unwrap();
            if index >= WARMUP {
                decoded.extend(block);
                original.extend(voice(index));
            }
        }
        let difference_db = 20.0 * (rms(&decoded) / rms(&original)).log10();
        assert!(difference_db.abs() < 1.0, "{difference_db} dB");
    }

    #[test]
    fn fec_recovers_a_lost_block_better_than_extrapolation() {
        let packets = encode_stream(120);
        let (mut fec, mut plc) = (0.0, 0.0);
        let positions = (WARMUP..115).step_by(5);
        let count = positions.len() as f32;
        for missing in positions {
            fec += replacement_error(&packets, missing, true) / count;
            plc += replacement_error(&packets, missing, false) / count;
        }
        println!("mean relative error: fec={fec:.3} plc={plc:.3}");
        assert!(fec < plc * 0.8, "fec={fec} plc={plc}");
    }

    #[test]
    fn pcm_round_trips_and_concealment_fades_out() {
        let mut encoder = AudioEncoder::new(Codec::Pcm16, 0).unwrap();
        let mut decoder = AudioDecoder::new().unwrap();
        assert_eq!(encoder.codec_id(), CODEC_PCM16);
        let payload = encoder.encode(&[0.5; FRAMES_PER_BLOCK]).unwrap();
        assert_eq!(decoder.decode(CODEC_PCM16, &payload).unwrap()[0], 0.5);
        assert_eq!(decoder.conceal(None)[0], 0.25);
        assert_eq!(decoder.conceal(None)[0], 0.125);
        decoder.reset().unwrap();
        assert_eq!(decoder.conceal(None)[0], 0.0);
    }

    #[test]
    fn invalid_payloads_are_rejected_without_panicking() {
        let mut decoder = AudioDecoder::new().unwrap();
        assert!(decoder.decode(CODEC_PCM16, &[0; 10]).is_err());
        assert!(decoder.decode(CODEC_OPUS, &[]).is_err());
        assert!(matches!(
            decoder.decode(9, &[]),
            Err(CodecError::UnsupportedCodec(9))
        ));
        for byte in 0..=255_u8 {
            let _ = decoder.decode(CODEC_OPUS, &[byte; 40]);
        }
    }
}
