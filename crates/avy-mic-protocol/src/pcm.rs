//! Conversion between engine float samples and protocol PCM16 blocks.

use crate::{FRAMES_PER_BLOCK, PCM_BLOCK_BYTES};

/// Converts one fixed `f32` block to signed 16-bit little-endian PCM.
///
/// Non-finite samples become silence and finite samples are clamped to
/// `[-1.0, 1.0]` before symmetric 16-bit scaling (`-1.0` maps to `-32768`,
/// `1.0` maps to `32767`).
pub fn encode_pcm16(samples: &[f32; FRAMES_PER_BLOCK]) -> [u8; PCM_BLOCK_BYTES] {
    let mut bytes = [0_u8; PCM_BLOCK_BYTES];
    for (index, sample) in samples.iter().enumerate() {
        let finite = if sample.is_finite() {
            sample.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let scaled = (finite * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16;
        bytes[index * 2..index * 2 + 2].copy_from_slice(&scaled.to_le_bytes());
    }
    bytes
}

/// Converts one fixed signed 16-bit little-endian PCM block to `f32` samples.
///
/// Samples are scaled by `1 / 32768.0`, matching [`encode_pcm16`].
pub fn decode_pcm16(bytes: &[u8; PCM_BLOCK_BYTES]) -> [f32; FRAMES_PER_BLOCK] {
    let mut samples = [0.0_f32; FRAMES_PER_BLOCK];
    for (index, sample) in samples.iter_mut().enumerate() {
        let value = i16::from_le_bytes([bytes[index * 2], bytes[index * 2 + 1]]);
        *sample = f32::from(value) / 32_768.0;
    }
    samples
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_representable_values_and_clamps() {
        let mut input = [0.0_f32; FRAMES_PER_BLOCK];
        input[0] = 0.5;
        input[1] = -0.5;
        input[2] = 2.0;
        input[3] = -2.0;
        input[4] = f32::NAN;
        let bytes = encode_pcm16(&input);
        let output = decode_pcm16(&bytes);

        assert_eq!(i16::from_le_bytes([bytes[0], bytes[1]]), 16_384);
        assert_eq!(i16::from_le_bytes([bytes[2], bytes[3]]), -16_384);
        assert_eq!(i16::from_le_bytes([bytes[4], bytes[5]]), i16::MAX);
        assert_eq!(i16::from_le_bytes([bytes[6], bytes[7]]), i16::MIN);
        assert_eq!(i16::from_le_bytes([bytes[8], bytes[9]]), 0);
        assert!((output[0] - 0.5).abs() < 1e-6);
        assert!((output[1] + 0.5).abs() < 1e-6);
        assert!(output[2] > 0.999);
        assert!(output[3] <= -1.0);
        assert_eq!(output[4], 0.0);
    }
}
