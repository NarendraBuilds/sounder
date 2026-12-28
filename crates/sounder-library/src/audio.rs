//! Playback buffers, preview WAVs and waveforms. Decoding happens outside every lock; the LRU
//! cache is only locked for lookups and inserts.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

use sounder_dsp::analysis;
use sounder_model::{Clip, ENGINE_SAMPLE_RATE};

use crate::cache::CacheKey;
use crate::{Library, LibraryError, Result, db, decode, import};

/// Accepted output rates for [`Library::render_wav`].
const MIN_WAV_RATE: u32 = 8_000;
const MAX_WAV_RATE: u32 = 192_000;
/// Fade applied where `render_wav` truncates, ms.
const TRUNCATE_FADE_MS: u32 = 10;
/// Largest waveform resolution served.
const MAX_BUCKETS: usize = 100_000;

/// Hash of everything that affects the rendered buffer.
fn render_hash(clip: &Clip) -> u64 {
    let mut h = DefaultHasher::new();
    serde_json::to_string(&clip.settings).unwrap_or_default().hash(&mut h);
    clip.norm_gain_db.to_bits().hash(&mut h);
    clip.file_name.hash(&mut h);
    h.finish()
}

impl Library {
    fn load_clip_or_not_found(&self, id: &str) -> Result<Clip> {
        self.read(|conn| db::require_clip(conn, id))
    }

    /// Decoded source, mono at the engine rate (cached).
    fn source_audio(&self, clip: &Clip) -> Result<Arc<[f32]>> {
        let key = CacheKey::source(&clip.id);
        if let Some(buf) = self.cache.lock().get(&key) {
            return Ok(buf);
        }
        let path = import::original_path(&self.clips_dir(), clip)?;
        let decoded = decode::decode_file(&path, None).map_err(|e| match e {
            LibraryError::Io(io) if io.kind() == std::io::ErrorKind::NotFound => {
                LibraryError::NotFound(format!("audio file of clip {} is missing", clip.id))
            }
            other => other,
        })?;
        let mono = if decoded.sample_rate == ENGINE_SAMPLE_RATE {
            decoded.mono
        } else {
            analysis::resample(&decoded.mono, decoded.sample_rate, ENGINE_SAMPLE_RATE)
        };
        let buf: Arc<[f32]> = mono.into();
        self.cache.lock().insert(key, buf.clone());
        Ok(buf)
    }

    /// Rendered playback buffer (48 kHz mono, clip settings + normalization applied). Cached.
    pub fn playback_buffer(&self, id: &str) -> Result<Arc<[f32]>> {
        let clip = self.load_clip_or_not_found(id)?;
        let key = CacheKey::rendered(id, render_hash(&clip));
        if let Some(buf) = self.cache.lock().get(&key) {
            return Ok(buf);
        }
        let source = self.source_audio(&clip)?;
        let mut rendered = sounder_dsp::render::render_clip(&source, ENGINE_SAMPLE_RATE, &clip.settings, clip.norm_gain_db);
        for s in &mut rendered {
            *s = sounder_dsp::util::sanitize(*s);
        }
        let buf: Arc<[f32]> = rendered.into();
        self.cache.lock().insert(key, buf.clone());
        Ok(buf)
    }

    /// Mono 16-bit WAV of the rendered clip at `sample_rate` (8–192 kHz), truncated to `max_ms`
    /// (with a short fade-out at the cut).
    pub fn render_wav(&self, id: &str, sample_rate: u32, max_ms: Option<u32>) -> Result<Vec<u8>> {
        if !(MIN_WAV_RATE..=MAX_WAV_RATE).contains(&sample_rate) {
            return Err(LibraryError::Invalid(format!("unsupported WAV sample rate {sample_rate} Hz")));
        }
        let buffer = self.playback_buffer(id)?;
        let mut out = if sample_rate == ENGINE_SAMPLE_RATE {
            buffer.to_vec()
        } else {
            analysis::resample(&buffer, ENGINE_SAMPLE_RATE, sample_rate)
        };
        if let Some(max_ms) = max_ms {
            let max_len = (max_ms as u64 * sample_rate as u64 / 1000) as usize;
            if out.len() > max_len {
                out.truncate(max_len);
                let fade = ((TRUNCATE_FADE_MS as u64 * sample_rate as u64 / 1000) as usize).min(out.len());
                let start = out.len() - fade;
                for (i, s) in out[start..].iter_mut().enumerate() {
                    *s *= 1.0 - (i + 1) as f32 / fade as f32;
                }
            }
        }
        crate::wav::encode_mono_i16(&out, sample_rate)
    }

    /// Waveform peaks (0..1) of the *source* (so the trim editor can show the full file).
    /// `buckets` is capped at 100 000; 0 gives an empty vector.
    pub fn waveform(&self, id: &str, buckets: usize) -> Result<Vec<f32>> {
        let clip = self.load_clip_or_not_found(id)?;
        if buckets == 0 {
            return Ok(Vec::new());
        }
        let source = self.source_audio(&clip)?;
        Ok(analysis::waveform_peaks(&source, buckets.min(MAX_BUCKETS)))
    }

    /// Absolute path of a clip's original file.
    pub fn clip_path(&self, id: &str) -> Result<PathBuf> {
        let clip = self.load_clip_or_not_found(id)?;
        import::original_path(&self.clips_dir(), &clip)
    }
}
