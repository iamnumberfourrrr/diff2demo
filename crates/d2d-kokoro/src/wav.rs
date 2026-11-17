//! Minimal RIFF/WAVE writer. We write 16-bit PCM rather than the 32-bit float the TS
//! `RawAudio.save` produces: every consumer (ffmpeg, the browser, the demo mixer) reads both,
//! and 16-bit halves the file size and needs no float-WAV extension header.

use std::path::Path;

use d2d_types::Result;

/// Writes mono `samples` (nominally in -1.0..=1.0; out-of-range values are clamped) at `rate`.
pub fn write_pcm16(path: &Path, samples: &[f32], rate: u32) -> Result<()> {
    std::fs::write(path, encode_pcm16(samples, rate)).map_err(|e| d2d_types::Error(format!("Writing {} failed: {e}", path.display())))
}

fn encode_pcm16(samples: &[f32], rate: u32) -> Vec<u8> {
    const CHANNELS: u16 = 1;
    const BITS: u16 = 16;
    let data_len = (samples.len() * 2) as u32;
    let block_align = CHANNELS * BITS / 8;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&CHANNELS.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * u32::from(block_align)).to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&BITS.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        // NaN (a broken model output) maps to silence rather than an undefined cast.
        let v = if s.is_nan() { 0.0 } else { s.clamp(-1.0, 1.0) };
        out.extend_from_slice(&((v * 32767.0).round() as i16).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_samples_are_well_formed() {
        let bytes = encode_pcm16(&[0.0, 1.0, -1.0, 2.0, f32::NAN], 24_000);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 24_000);
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 10);
        assert_eq!(bytes.len(), 54);
        let s = |i: usize| i16::from_le_bytes([bytes[44 + 2 * i], bytes[45 + 2 * i]]);
        assert_eq!((s(0), s(1), s(2), s(3), s(4)), (0, 32767, -32767, 32767, 0));
    }
}
