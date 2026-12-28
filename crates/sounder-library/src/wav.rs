//! 16-bit PCM WAV encoding.

use std::io::Cursor;

use crate::{LibraryError, Result};

/// Encode mono `samples` (clamped to -1..=1, NaN as silence) as a 16-bit PCM WAV file.
pub(crate) fn encode_mono_i16(samples: &[f32], sample_rate: u32) -> Result<Vec<u8>> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut cursor = Cursor::new(Vec::with_capacity(44 + samples.len() * 2));
    {
        let mut writer = hound::WavWriter::new(&mut cursor, spec).map_err(wav_err)?;
        for &s in samples {
            let s = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
            writer.write_sample((s * i16::MAX as f32).round() as i16).map_err(wav_err)?;
        }
        writer.finalize().map_err(wav_err)?;
    }
    Ok(cursor.into_inner())
}

fn wav_err(e: hound::Error) -> LibraryError {
    match e {
        hound::Error::IoError(io) => LibraryError::Io(io),
        other => LibraryError::Invalid(format!("could not encode WAV: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_readable_wav() {
        let samples: Vec<f32> = (0..480).map(|i| (i as f32 / 480.0) * 2.0 - 1.0).chain([f32::NAN, 3.0]).collect();
        let bytes = encode_mono_i16(&samples, 24_000).unwrap();
        let reader = hound::WavReader::new(Cursor::new(bytes)).unwrap();
        let spec = reader.spec();
        assert_eq!(spec.channels, 1);
        assert_eq!(spec.sample_rate, 24_000);
        assert_eq!(spec.bits_per_sample, 16);
        let decoded: Vec<i16> = reader.into_samples::<i16>().map(|s| s.unwrap()).collect();
        assert_eq!(decoded.len(), samples.len());
        assert_eq!(decoded[0], -i16::MAX);
        assert_eq!(decoded[480], 0);
        assert_eq!(decoded[481], i16::MAX);
    }
}
