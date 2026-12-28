//! Audio decoding with symphonia (any container/codec it supports) to mono `f32`.

use std::io::Cursor;
use std::path::Path;

use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;

use crate::{LibraryError, Result};

/// Longest clip the library accepts.
pub(crate) const MAX_DURATION_MS: u64 = 10 * 60 * 1000;

/// Consecutive corrupt packets tolerated before decoding is abandoned.
const MAX_CONSECUTIVE_ERRORS: usize = 64;

/// Decoded audio, downmixed to mono at the source sample rate.
#[derive(Debug, Clone)]
pub(crate) struct DecodedAudio {
    pub mono: Vec<f32>,
    pub sample_rate: u32,
    pub channels: u16,
}

impl DecodedAudio {
    /// Length in ms (floor).
    pub(crate) fn duration_ms(&self) -> u64 {
        self.mono.len() as u64 * 1000 / self.sample_rate.max(1) as u64
    }
}

/// Decode an in-memory file. `ext` is the file extension hint (`mp3`, `wav`, …).
pub(crate) fn decode_bytes(bytes: Vec<u8>, ext: Option<&str>, max_ms: Option<u64>) -> Result<DecodedAudio> {
    decode_source(Box::new(Cursor::new(bytes)), ext, max_ms)
}

/// Decode a file from disk.
pub(crate) fn decode_file(path: &Path, max_ms: Option<u64>) -> Result<DecodedAudio> {
    let file = std::fs::File::open(path)?;
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    decode_source(Box::new(file), ext.as_deref(), max_ms)
}

fn ffmpeg_hint() -> &'static str {
    "convert it to mp3, wav, flac or ogg/vorbis first (e.g. `ffmpeg -i input.opus output.ogg`)"
}

fn opus_error() -> LibraryError {
    LibraryError::Decode(format!("Opus audio is not supported; {}", ffmpeg_hint()))
}

fn decode_source(source: Box<dyn MediaSource>, ext: Option<&str>, max_ms: Option<u64>) -> Result<DecodedAudio> {
    let ext = ext.map(str::to_ascii_lowercase);
    let is_opus_like = matches!(ext.as_deref(), Some("opus"));
    let mss = MediaSourceStream::new(source, MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    if let Some(ext) = ext.as_deref() {
        hint.with_extension(ext);
    }
    let mut reader = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| {
            if is_opus_like {
                return opus_error();
            }
            match e {
                SymphoniaError::Unsupported(_) => LibraryError::Decode(format!(
                    "unrecognized or unsupported audio format{}; {}",
                    ext.as_deref().map(|x| format!(" (.{x})")).unwrap_or_default(),
                    ffmpeg_hint()
                )),
                SymphoniaError::IoError(io) => LibraryError::Decode(format!("could not read audio data: {io}")),
                other => LibraryError::Decode(other.to_string()),
            }
        })?;

    let track = reader
        .default_track(TrackType::Audio)
        .ok_or_else(|| LibraryError::Decode("the file contains no audio track".into()))?;
    let track_id = track.id;
    let params = match &track.codec_params {
        Some(CodecParameters::Audio(p)) => p.clone(),
        _ => return Err(LibraryError::Decode("the file contains no audio track".into())),
    };
    if params.codec == CODEC_ID_OPUS {
        return Err(opus_error());
    }
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|e| match e {
            SymphoniaError::Unsupported(what) => {
                LibraryError::Decode(format!("unsupported audio codec ({what}); {}", ffmpeg_hint()))
            }
            other => LibraryError::Decode(other.to_string()),
        })?;

    let mut sample_rate = params.sample_rate.unwrap_or(0);
    let mut channels = params.channels.as_ref().map(|c| c.count()).unwrap_or(0);
    let mut mono: Vec<f32> = Vec::new();
    let mut interleaved: Vec<f32> = Vec::new();
    let mut consecutive_errors = 0usize;
    let mut decoded_any = false;

    loop {
        let packet = match reader.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymphoniaError::ResetRequired) => break,
            Err(SymphoniaError::DecodeError(msg)) => {
                consecutive_errors += 1;
                if consecutive_errors > MAX_CONSECUTIVE_ERRORS {
                    return Err(LibraryError::Decode(format!("corrupt audio stream: {msg}")));
                }
                continue;
            }
            Err(e) => {
                if decoded_any {
                    tracing::warn!(error = %e, "stopping decode early");
                    break;
                }
                return Err(LibraryError::Decode(e.to_string()));
            }
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                consecutive_errors = 0;
                decoded_any = true;
                let spec = buf.spec();
                if spec.rate() > 0 {
                    sample_rate = spec.rate();
                }
                let ch = spec.channels().count().max(1);
                channels = channels.max(ch);
                buf.copy_to_vec_interleaved(&mut interleaved);
                if ch == 1 {
                    mono.extend_from_slice(&interleaved);
                } else {
                    mono.extend(sounder_dsp::analysis::downmix(&interleaved, ch));
                }
            }
            Err(SymphoniaError::DecodeError(msg)) => {
                consecutive_errors += 1;
                if consecutive_errors > MAX_CONSECUTIVE_ERRORS {
                    return Err(LibraryError::Decode(format!("corrupt audio stream: {msg}")));
                }
                continue;
            }
            Err(SymphoniaError::IoError(e)) => {
                consecutive_errors += 1;
                if consecutive_errors > MAX_CONSECUTIVE_ERRORS {
                    return Err(LibraryError::Decode(format!("could not read audio data: {e}")));
                }
                continue;
            }
            Err(SymphoniaError::ResetRequired) => break,
            Err(e) => return Err(LibraryError::Decode(e.to_string())),
        }
        if let Some(max) = max_ms
            && sample_rate > 0
            && mono.len() as u64 * 1000 / sample_rate as u64 > max
        {
            return Err(LibraryError::Invalid(format!("audio is longer than {} minutes", max / 60_000)));
        }
    }

    if sample_rate == 0 {
        return Err(LibraryError::Decode("unknown sample rate".into()));
    }
    if mono.is_empty() {
        return Err(LibraryError::Decode("no audio samples could be decoded".into()));
    }
    for s in &mut mono {
        if !s.is_finite() {
            *s = 0.0;
        }
    }
    Ok(DecodedAudio { mono, sample_rate, channels: channels.clamp(1, u16::MAX as usize) as u16 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav_bytes(channels: u16, rate: u32, frames: usize) -> Vec<u8> {
        let spec = hound::WavSpec { channels, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut w = hound::WavWriter::new(&mut cursor, spec).unwrap();
            for i in 0..frames {
                for c in 0..channels {
                    let v = if c == 0 { 0.5 } else { -0.5 };
                    let v = v * if i % 2 == 0 { 1.0 } else { 0.5 };
                    w.write_sample((v * i16::MAX as f32) as i16).unwrap();
                }
            }
            w.finalize().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn decodes_mono_wav() {
        let d = decode_bytes(wav_bytes(1, 48_000, 4800), Some("wav"), None).unwrap();
        assert_eq!(d.sample_rate, 48_000);
        assert_eq!(d.channels, 1);
        assert_eq!(d.mono.len(), 4800);
        assert!((d.mono[0] - 0.5).abs() < 0.01);
        assert_eq!(d.duration_ms(), 100);
    }

    #[test]
    fn downmixes_stereo() {
        let d = decode_bytes(wav_bytes(2, 44_100, 441), Some("wav"), None).unwrap();
        assert_eq!(d.sample_rate, 44_100);
        assert_eq!(d.channels, 2);
        assert_eq!(d.mono.len(), 441);
        assert!(d.mono[0].abs() < 0.01, "left and right cancel out");
    }

    #[test]
    fn decodes_without_extension_hint() {
        let d = decode_bytes(wav_bytes(1, 16_000, 160), None, None).unwrap();
        assert_eq!(d.sample_rate, 16_000);
    }

    #[test]
    fn rejects_garbage() {
        let err = decode_bytes(b"definitely not audio".repeat(50), Some("mp3"), None).unwrap_err();
        assert!(matches!(err, LibraryError::Decode(_)), "{err}");
    }

    #[test]
    fn opus_has_clear_error() {
        let err = decode_bytes(b"OggS-not-really".repeat(10), Some("opus"), None).unwrap_err();
        assert!(err.to_string().contains("ffmpeg"), "{err}");
    }

    #[test]
    fn enforces_max_duration() {
        let err = decode_bytes(wav_bytes(1, 8_000, 8_000 * 3), Some("wav"), Some(2_000)).unwrap_err();
        assert!(matches!(err, LibraryError::Invalid(_)), "{err}");
    }
}
