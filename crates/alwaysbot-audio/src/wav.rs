//! Minimal WAV writing and reading: mono, 16-bit PCM.

use std::io::{self, Read, Write};

/// Encodes mono `f32` samples as a 16-bit PCM WAV file.
pub fn encode(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // bytes per second
    out.extend_from_slice(&2u16.to_le_bytes()); // bytes per frame
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

pub fn write(mut to: impl Write, samples: &[f32], sample_rate: u32) -> io::Result<()> {
    to.write_all(&encode(samples, sample_rate))
}

/// Reads a 16-bit PCM WAV file. Returns the samples of the first channel and
/// the sample rate.
pub fn read(mut from: impl Read) -> io::Result<(Vec<f32>, u32)> {
    let invalid = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why.to_string());
    let mut bytes = Vec::new();
    from.read_to_end(&mut bytes)?;
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(invalid("not a WAV file"));
    }

    let mut format: Option<(u16, u32)> = None; // channels, rate
    let mut offset = 12;
    while offset + 8 <= bytes.len() {
        let id = &bytes[offset..offset + 4];
        let len = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize;
        let body_start = offset + 8;
        let body_end = body_start.saturating_add(len).min(bytes.len());
        let body = &bytes[body_start..body_end];
        if id == b"fmt " {
            if body.len() < 16 {
                return Err(invalid("truncated WAV header"));
            }
            let kind = u16::from_le_bytes([body[0], body[1]]);
            let channels = u16::from_le_bytes([body[2], body[3]]);
            let rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
            let bits = u16::from_le_bytes([body[14], body[15]]);
            // WAVE_FORMAT_EXTENSIBLE, as some programs write even for plain
            // PCM, names the real format in the first two bytes of its
            // sub-format.
            let pcm = kind == 1 || (kind == 0xFFFE && body.len() >= 26 && body[24..26] == [1, 0]);
            if !pcm || bits != 16 || channels == 0 {
                return Err(invalid("only 16-bit PCM WAV files are supported"));
            }
            format = Some((channels, rate));
        } else if id == b"data" {
            let (channels, rate) = format.ok_or_else(|| invalid("WAV data before its format"))?;
            let samples = body
                .chunks_exact(2 * usize::from(channels))
                .map(|frame| f32::from(i16::from_le_bytes([frame[0], frame[1]])) / 32768.0)
                .collect();
            return Ok((samples, rate));
        }
        // Chunks are padded to an even length.
        offset = body_start + len + (len & 1);
    }
    Err(invalid("the WAV file has no audio data"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_samples() {
        let samples = [0.0, 0.5, -0.5, 1.0, -1.0];
        let bytes = encode(&samples, 16_000);
        assert_eq!(bytes.len(), 44 + 10);
        let (read_back, rate) = read(bytes.as_slice()).unwrap();
        assert_eq!(rate, 16_000);
        for (a, b) in samples.iter().zip(&read_back) {
            assert!((a - b).abs() < 1e-3);
        }
    }

    #[test]
    fn reads_the_extensible_header_and_skips_other_chunks() {
        let plain = encode(&[0.25, -0.25], 22_050);
        let mut bytes = plain[..12].to_vec();
        // A padding chunk before the format, as macOS writes.
        bytes.extend_from_slice(b"FLLR");
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&40u32.to_le_bytes());
        let mut format = plain[20..36].to_vec();
        format[0..2].copy_from_slice(&0xFFFEu16.to_le_bytes());
        bytes.extend_from_slice(&format);
        bytes.extend_from_slice(&22u16.to_le_bytes()); // extension size
        bytes.extend_from_slice(&16u16.to_le_bytes()); // valid bits
        bytes.extend_from_slice(&4u32.to_le_bytes()); // channel mask
        bytes.extend_from_slice(&[
            1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71,
        ]);
        bytes.extend_from_slice(&plain[36..]);
        let (samples, rate) = read(bytes.as_slice()).unwrap();
        assert_eq!(rate, 22_050);
        assert_eq!(samples.len(), 2);
        assert!((samples[0] - 0.25).abs() < 1e-3);
    }

    #[test]
    fn reads_a_stream_whose_sizes_are_unknown() {
        // A program writing to a pipe cannot go back to fill in sizes.
        let mut bytes = encode(&[0.5, 0.5, 0.5], 22_050);
        bytes[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        let (samples, _) = read(bytes.as_slice()).unwrap();
        assert_eq!(samples.len(), 3);
    }

    #[test]
    fn rejects_other_files() {
        assert!(read(&b"not a wav file at all"[..]).is_err());
        let mut bytes = encode(&[0.0], 16_000);
        bytes[34] = 8; // 8-bit samples
        assert!(read(bytes.as_slice()).is_err());
        assert!(read(&encode(&[], 16_000)[..36]).is_err());
    }
}
