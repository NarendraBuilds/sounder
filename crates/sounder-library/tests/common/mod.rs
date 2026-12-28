//! Shared fixtures for the integration tests.
#![allow(dead_code)]

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use sounder_library::Library;
use sounder_model::{Clip, Facet, ImportOptions, ImportResult};

/// A library in a temp directory (deleted on drop).
pub struct TestLib {
    pub dir: tempfile::TempDir,
    pub lib: Arc<Library>,
}

impl std::ops::Deref for TestLib {
    type Target = Library;
    fn deref(&self) -> &Library {
        &self.lib
    }
}

pub fn open() -> TestLib {
    let dir = tempfile::tempdir().expect("tempdir");
    let lib = Library::open(dir.path()).expect("open library");
    TestLib { dir, lib }
}

/// Sine wave, `ms` long.
pub fn sine(freq: f32, ms: u32, rate: u32, amp: f32) -> Vec<f32> {
    let n = (ms as u64 * rate as u64 / 1000) as usize;
    (0..n).map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / rate as f32).sin()).collect()
}

/// A different frequency on every call so fixtures never share a content hash.
pub fn unique_freq() -> f32 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    220.0 + 7.0 * NEXT.fetch_add(1, Ordering::Relaxed) as f32
}

/// 16-bit PCM WAV bytes. `interleaved` holds `channels` samples per frame.
pub fn wav_bytes(interleaved: &[f32], rate: u32, channels: u16) -> Vec<u8> {
    let spec = hound::WavSpec { channels, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut writer = hound::WavWriter::new(&mut cursor, spec).expect("wav writer");
        for s in interleaved {
            writer.write_sample((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).expect("write sample");
        }
        writer.finalize().expect("finalize wav");
    }
    cursor.into_inner()
}

pub fn write_wav(path: &Path, interleaved: &[f32], rate: u32, channels: u16) {
    std::fs::write(path, wav_bytes(interleaved, rate, channels)).expect("write wav");
}

/// Import options without heuristics (no auto-tags, no trim).
pub fn plain_opts(name: &str) -> ImportOptions {
    ImportOptions { name: Some(name.to_owned()), auto_tag: false, trim_silence: false, ..ImportOptions::default() }
}

pub fn expect_clip(result: ImportResult) -> Clip {
    match result.clip {
        Some(clip) if result.error.is_none() => clip,
        _ => panic!("import of {} failed: {:?}", result.input, result.error),
    }
}

/// Import a mono 48 kHz clip of `ms` milliseconds with unique audio.
pub fn add_clip(lib: &Library, name: &str, ms: u32) -> Clip {
    let samples = sine(unique_freq(), ms, 48_000, 0.4);
    expect_clip(lib.import_samples(name, &samples, 48_000, &plain_opts(name)))
}

/// Like [`add_clip`] with initial tags.
pub fn add_tagged(lib: &Library, name: &str, ms: u32, tags: &[(Facet, &[&str])]) -> Clip {
    let samples = sine(unique_freq(), ms, 48_000, 0.4);
    let mut opts = plain_opts(name);
    for (facet, values) in tags {
        opts.tags.insert(*facet, values.iter().map(|v| (*v).to_owned()).collect());
    }
    expect_clip(lib.import_samples(name, &samples, 48_000, &opts))
}

/// Names of `clips`, in order.
pub fn names(clips: &[Clip]) -> Vec<&str> {
    clips.iter().map(|c| c.name.as_str()).collect()
}
