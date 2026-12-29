//! Import pipeline (PRD §8.3): validate → store the original under `clips/` → decode → measure
//! loudness → normalization gain → silence trim → auto-tag → insert.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use sounder_dsp::analysis;
use sounder_model::{
    Clip, ClipPatch, ClipSettings, ContentRating, DEFAULT_LIMITER_CEILING_DB, Facet, ImportOptions, ImportResult, License,
    LoudnessProfile, Provenance,
};

use crate::clips::{self, clean_name};
use crate::decode::{self, DecodedAudio, MAX_DURATION_MS};
use crate::{Change, DbResultExt, Library, LibraryError, Result, autotag, collections, db, facets, ids, wav};

/// Largest file accepted for import.
pub(crate) const MAX_IMPORT_BYTES: u64 = 100 * 1024 * 1024;
/// Prefix of in-flight import files inside `clips/` (removed at startup if left behind).
const TEMP_PREFIX: &str = ".import-";
/// Integrated loudness above which a clip is classified as loud.
const LOUD_LUFS: f32 = -9.0;
/// Sample magnitude treated as clipping.
const CLIP_LEVEL: f32 = 0.999;
/// Consecutive clipped samples needed to warn about clipping.
const CLIP_RUN: usize = 3;
/// Accepted sample rates for raw sample imports.
const MIN_RATE: u32 = 8_000;
const MAX_RATE: u32 = 384_000;
/// Bound on the normalization gain so broken measurements cannot blow up playback.
const MAX_NORM_GAIN_DB: f32 = 40.0;

/// Metadata that replaces the analysed defaults (pack imports).
#[derive(Debug, Clone)]
pub(crate) struct Overrides {
    pub name: String,
    pub tags: BTreeMap<Facet, Vec<String>>,
    pub settings: ClipSettings,
    pub content_rating: ContentRating,
    pub loudness_profile: LoudnessProfile,
    pub misleading: bool,
    pub transcript: Option<String>,
    pub provenance: Option<Provenance>,
}

/// Extra behaviour for internal callers.
#[derive(Debug, Clone, Default)]
pub(crate) struct Extras {
    pub overrides: Option<Overrides>,
    /// Starter-pack key recorded in `meta` in the same transaction as the insert.
    pub starter_key: Option<String>,
    /// Return the existing clip instead of importing identical audio again.
    pub skip_duplicates: bool,
    /// Metadata applied after auto-tagging, before the insert (see [`Library::import_file_with_patch`]).
    pub finish: Option<ClipPatch>,
}

/// What is being imported.
pub(crate) enum Payload<'a> {
    File(&'a Path),
    Bytes { file_name: &'a str, bytes: &'a [u8] },
    Samples { name: &'a str, samples: &'a [f32], sample_rate: u32 },
}

/// Delete leftovers of interrupted imports.
pub(crate) fn remove_stale_temp_files(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with(TEMP_PREFIX)
            && let Err(e) = std::fs::remove_file(entry.path())
        {
            tracing::warn!(path = %entry.path().display(), error = %e, "could not remove stale import file");
        }
    }
}

/// Lowercase alphanumeric extension of a file name, if it has a plausible one.
pub(crate) fn extension_of(file_name: &str) -> Option<String> {
    let ext = Path::new(file_name).extension()?.to_str()?.to_ascii_lowercase();
    (!ext.is_empty() && ext.len() <= 8 && ext.chars().all(|c| c.is_ascii_alphanumeric())).then_some(ext)
}

/// Display name derived from a file name: stem, separators as spaces, whitespace collapsed.
pub(crate) fn name_from_file(file_name: &str) -> String {
    let stem = Path::new(file_name).file_stem().and_then(|s| s.to_str()).unwrap_or(file_name);
    clean_name(&stem.replace(['_', '+'], " "))
}

/// Lowercase hex SHA-256 of `bytes`.
pub(crate) fn content_hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes).as_slice())
}

fn too_large() -> LibraryError {
    LibraryError::Invalid(format!("file is larger than {} MB", MAX_IMPORT_BYTES / (1024 * 1024)))
}

/// Encoded original plus what is known about it before decoding.
struct Source {
    bytes: Vec<u8>,
    ext: Option<String>,
    default_name: String,
    /// Already-decoded audio (raw sample imports).
    decoded: Option<DecodedAudio>,
}

fn read_source(payload: &Payload<'_>) -> Result<Source> {
    match payload {
        Payload::File(path) => {
            let meta = std::fs::metadata(path)?;
            if !meta.is_file() {
                return Err(LibraryError::Invalid(format!("{} is not a file", path.display())));
            }
            if meta.len() > MAX_IMPORT_BYTES {
                return Err(too_large());
            }
            let file_name = path.file_name().and_then(|f| f.to_str()).unwrap_or("clip");
            Ok(Source {
                bytes: std::fs::read(path)?,
                ext: extension_of(file_name),
                default_name: name_from_file(file_name),
                decoded: None,
            })
        }
        Payload::Bytes { file_name, bytes } => {
            if bytes.len() as u64 > MAX_IMPORT_BYTES {
                return Err(too_large());
            }
            if bytes.is_empty() {
                return Err(LibraryError::Decode("the file is empty".into()));
            }
            Ok(Source {
                bytes: bytes.to_vec(),
                ext: extension_of(file_name),
                default_name: name_from_file(file_name),
                decoded: None,
            })
        }
        Payload::Samples { name, samples, sample_rate } => {
            if !(MIN_RATE..=MAX_RATE).contains(sample_rate) {
                return Err(LibraryError::Invalid(format!("unsupported sample rate {sample_rate} Hz")));
            }
            if samples.is_empty() {
                return Err(LibraryError::Invalid("no samples to import".into()));
            }
            if samples.len() as u64 * 1000 / *sample_rate as u64 > MAX_DURATION_MS {
                return Err(LibraryError::Invalid(format!("audio is longer than {} minutes", MAX_DURATION_MS / 60_000)));
            }
            let mono: Vec<f32> = samples.iter().map(|s| if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 }).collect();
            let bytes = wav::encode_mono_i16(&mono, *sample_rate)?;
            if bytes.len() as u64 > MAX_IMPORT_BYTES {
                return Err(too_large());
            }
            Ok(Source {
                bytes,
                ext: Some("wav".into()),
                default_name: clean_name(name),
                decoded: Some(DecodedAudio { mono, sample_rate: *sample_rate, channels: 1 }),
            })
        }
    }
}

fn has_clipping(samples: &[f32]) -> bool {
    let mut run = 0usize;
    for s in samples {
        if s.abs() >= CLIP_LEVEL {
            run += 1;
            if run >= CLIP_RUN {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

fn ms_of(samples: usize, rate: u32) -> u32 {
    (samples as u64 * 1000 / rate.max(1) as u64).min(u32::MAX as u64) as u32
}

fn max_profile(a: LoudnessProfile, b: LoudnessProfile) -> LoudnessProfile {
    let rank = |p: LoudnessProfile| match p {
        LoudnessProfile::Normal => 0,
        LoudnessProfile::Loud => 1,
        LoudnessProfile::EarRape => 2,
    };
    if rank(b) > rank(a) { b } else { a }
}

/// Analysis results that become clip fields.
struct Analysis {
    lufs: Option<f32>,
    peak_dbtp: Option<f32>,
    norm_gain_db: f32,
    start_ms: u32,
    end_ms: Option<u32>,
    warnings: Vec<String>,
}

fn analyse(audio: &DecodedAudio, opts: &ImportOptions, target_lufs: f32) -> Analysis {
    let mut warnings = Vec::new();
    let loudness = analysis::measure_loudness(&audio.mono, audio.sample_rate);
    let lufs = loudness.lufs.filter(|l| l.is_finite());
    let peak_dbtp = Some(loudness.peak_dbtp).filter(|p| p.is_finite());
    let norm_gain_db = if opts.normalize {
        let g = analysis::normalization_gain_db(&loudness, target_lufs, DEFAULT_LIMITER_CEILING_DB);
        if g.is_finite() { g.clamp(-MAX_NORM_GAIN_DB, MAX_NORM_GAIN_DB) } else { 0.0 }
    } else {
        0.0
    };
    if has_clipping(&audio.mono) {
        warnings.push("clipped peaks detected".to_owned());
    }
    let len = audio.mono.len();
    let source_ms = ms_of(len, audio.sample_rate);
    let (mut start_ms, mut end_ms) = (0, None);
    if opts.trim_silence {
        let threshold = if opts.silence_threshold_db.is_finite() { opts.silence_threshold_db } else { -50.0 };
        let (start, end) = analysis::detect_silence(&audio.mono, audio.sample_rate, threshold);
        let end = end.min(len);
        if end > start && (start > 0 || end < len) {
            start_ms = ms_of(start, audio.sample_rate);
            let end_trim_ms = if end < len { Some(ms_of(end, audio.sample_rate).max(start_ms + 1)) } else { None };
            end_ms = end_trim_ms.filter(|e| *e < source_ms);
            let trimmed = start_ms + end_ms.map_or(0, |e| source_ms.saturating_sub(e));
            if trimmed > 0 {
                warnings.push(format!("trimmed {trimmed} ms of silence"));
            }
        }
    }
    Analysis { lufs, peak_dbtp, norm_gain_db, start_ms, end_ms, warnings }
}

fn settings_from_options(opts: &ImportOptions, warnings: &mut Vec<String>) -> ClipSettings {
    let mut settings = ClipSettings::default();
    if let Some(emoji) = opts.emoji.as_deref() {
        match clips::normalize_emoji(emoji) {
            Some(e) => settings.emoji = e,
            None => warnings.push("emoji ignored (too long)".to_owned()),
        }
    }
    if let Some(color) = opts.color.as_deref() {
        match clips::normalize_color(color) {
            Some(c) => settings.color = c,
            None => warnings.push(format!("color {color:?} ignored (expected #rrggbb)")),
        }
    }
    settings
}

impl Library {
    /// Shared import pipeline. Never panics; every failure becomes `ImportResult::error`.
    pub(crate) fn import_with(&self, input: String, payload: Payload<'_>, opts: &ImportOptions, extras: Extras) -> ImportResult {
        match self.try_import(payload, opts, extras) {
            Ok((clip, warnings)) => ImportResult { input, clip: Some(clip), error: None, warnings },
            Err(e) => {
                tracing::info!(%input, error = %e, "import failed");
                ImportResult { input, clip: None, error: Some(e.to_string()), warnings: Vec::new() }
            }
        }
    }

    fn try_import(&self, payload: Payload<'_>, opts: &ImportOptions, extras: Extras) -> Result<(Clip, Vec<String>)> {
        let source = read_source(&payload)?;
        let hash = content_hash(&source.bytes);
        if extras.skip_duplicates
            && let Some(existing) = self.read(|conn| duplicate_of(conn, &hash))?
        {
            let warning = format!("skipped: identical audio is already in the library as \"{}\"", existing.name);
            return Ok((existing, vec![warning]));
        }

        let id = ids::new_id(ids::CLIP);
        let ext = source.ext.clone().unwrap_or_else(|| "audio".to_owned());
        let file_name = format!("{id}.{ext}");
        let clips_dir = self.clips_dir();
        std::fs::create_dir_all(&clips_dir)?;
        let final_path = clips_dir.join(&file_name);
        let temp_path = clips_dir.join(format!("{TEMP_PREFIX}{id}.{ext}"));

        // Store the original first (temp name; renamed once the clip is valid) so the encoded
        // bytes can be moved into the decoder instead of copied.
        let mut temp = TempFile::create(temp_path, &source.bytes)?;
        let audio = match source.decoded {
            Some(audio) => audio,
            None => decode::decode_bytes(source.bytes, source.ext.as_deref(), Some(MAX_DURATION_MS))?,
        };
        if audio.duration_ms() > MAX_DURATION_MS {
            return Err(LibraryError::Invalid(format!("audio is longer than {} minutes", MAX_DURATION_MS / 60_000)));
        }
        let target_lufs = self.library_settings().target_lufs;
        let target_lufs = if target_lufs.is_finite() { target_lufs.clamp(-40.0, 0.0) } else { -16.0 };
        let analysis = analyse(&audio, opts, target_lufs);
        let mut warnings = analysis.warnings.clone();
        let now = ids::now_ms();
        let source_ms = ms_of(audio.mono.len(), audio.sample_rate);

        let mut clip = match extras.overrides.clone() {
            Some(o) => self.clip_from_overrides(&id, &file_name, &audio, &analysis, o, now, &mut warnings)?,
            None => {
                let name = opts.name.as_deref().map(clean_name).filter(|n| !n.is_empty()).unwrap_or(source.default_name.clone());
                let name = if name.is_empty() { "Untitled clip".to_owned() } else { name };
                let mut tags = facets::normalize_tags(&opts.tags);
                let source_id = match opts.source_id.trim() {
                    "" => "local",
                    s => s,
                };
                let (mut content_rating, mut loudness_profile) = (ContentRating::Clean, LoudnessProfile::Normal);
                if opts.auto_tag {
                    let mut text = name.clone();
                    if let Some(attr) = opts.attribution.as_deref() {
                        text.push(' ');
                        text.push_str(attr);
                    }
                    let auto = autotag::auto_tag(&text, source_id, &tags);
                    autotag::merge(&mut tags, auto.tags);
                    content_rating = auto.content_rating;
                    if let Some(l) = auto.loudness {
                        loudness_profile = max_profile(loudness_profile, l);
                    }
                }
                if let Some(tags_patch) = extras.finish.as_ref().and_then(|f| f.tags.as_ref()) {
                    clips::apply_tag_patch(&mut tags, tags_patch);
                }
                if analysis.lufs.is_some_and(|l| l > LOUD_LUFS) {
                    loudness_profile = max_profile(loudness_profile, LoudnessProfile::Loud);
                }
                if tags.get(&Facet::MemeType).is_some_and(|v| v.iter().any(|x| x == "bass-boosted")) {
                    loudness_profile = max_profile(loudness_profile, LoudnessProfile::Loud);
                }
                let mut settings = settings_from_options(opts, &mut warnings);
                settings.start_ms = analysis.start_ms;
                settings.end_ms = analysis.end_ms;
                let provenance = clips::sanitize_provenance(&Provenance {
                    source_id: source_id.to_owned(),
                    source_url: opts.source_url.clone(),
                    license: opts.license,
                    attribution: opts.attribution.clone(),
                    imported_at: now,
                });
                Clip {
                    id: id.clone(),
                    name,
                    file_name: file_name.clone(),
                    source_duration_ms: source_ms,
                    duration_ms: clips::rendered_duration(audio.mono.len() as u64, audio.sample_rate, &settings),
                    source_sample_rate: audio.sample_rate,
                    source_channels: audio.channels,
                    lufs: analysis.lufs,
                    peak_dbtp: analysis.peak_dbtp,
                    norm_gain_db: analysis.norm_gain_db,
                    created_at: now,
                    play_count: 0,
                    last_played_at: None,
                    is_favorite: false,
                    favorite_order: None,
                    content_rating,
                    loudness_profile,
                    misleading: false,
                    transcript: None,
                    tags,
                    provenance: Some(provenance),
                    settings,
                }
            }
        };
        if let Some(finish) = &extras.finish {
            clips::apply_metadata(&mut clip, finish);
        }

        // Rename so a crash never leaves a partial file under a clip's name.
        temp.persist(&final_path)?;

        let frames = audio.mono.len() as u64;
        let starter_key = extras.starter_key.clone();
        let skip_duplicates = extras.skip_duplicates;
        let inserted = self.write(|conn| {
            if skip_duplicates && let Some(existing) = duplicate_of(conn, &hash)? {
                return Ok((Err(existing), Change::default()));
            }
            if let Some(key) = &starter_key
                && db::get_meta(conn, &format!("{}{key}", db::META_STARTER_PREFIX))?.is_some()
            {
                return Err(LibraryError::Invalid(format!("starter sound {key} is already installed")));
            }
            let duplicate = duplicate_of(conn, &hash)?;
            db::insert_clip(conn, &clip, frames, &hash)?;
            if let Some(key) = &starter_key {
                db::set_meta(conn, &format!("{}{key}", db::META_STARTER_PREFIX), &clip.id)?;
            }
            let mut change = Change::default();
            change.upsert(clip.id.clone());
            if clip.tags.get(&Facet::Agent).is_some_and(|a| !a.is_empty()) || collections::has_on_deck_smart(conn)? {
                change.pages();
            }
            Ok((Ok(duplicate), change))
        });
        match inserted {
            Ok(Ok(duplicate)) => {
                if let Some(dup) = duplicate {
                    warnings.push(format!("identical audio is already in the library as \"{}\"", dup.name));
                }
                Ok((clip, warnings))
            }
            Ok(Err(existing)) => {
                let _ = std::fs::remove_file(&final_path);
                let warning = format!("skipped: identical audio is already in the library as \"{}\"", existing.name);
                Ok((existing, vec![warning]))
            }
            Err(e) => {
                let _ = std::fs::remove_file(&final_path);
                Err(e)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn clip_from_overrides(
        &self,
        id: &str,
        file_name: &str,
        audio: &DecodedAudio,
        analysis: &Analysis,
        o: Overrides,
        now: i64,
        warnings: &mut Vec<String>,
    ) -> Result<Clip> {
        let source_ms = ms_of(audio.mono.len(), audio.sample_rate);
        let settings = match clips::sanitize_settings(&o.settings, source_ms) {
            Ok(s) => s,
            Err(e) => {
                warnings.push(format!("clip settings reset ({e})"));
                ClipSettings { start_ms: analysis.start_ms, end_ms: analysis.end_ms, ..ClipSettings::default() }
            }
        };
        let name = clean_name(&o.name);
        let provenance = o
            .provenance
            .as_ref()
            .map(|p| clips::sanitize_provenance(&Provenance { imported_at: now, ..p.clone() }))
            .unwrap_or_else(|| Provenance {
                source_id: "pack".into(),
                source_url: None,
                license: License::Unknown,
                attribution: None,
                imported_at: now,
            });
        Ok(Clip {
            id: id.to_owned(),
            name: if name.is_empty() { "Untitled clip".to_owned() } else { name },
            file_name: file_name.to_owned(),
            source_duration_ms: source_ms,
            duration_ms: clips::rendered_duration(audio.mono.len() as u64, audio.sample_rate, &settings),
            source_sample_rate: audio.sample_rate,
            source_channels: audio.channels,
            lufs: analysis.lufs,
            peak_dbtp: analysis.peak_dbtp,
            norm_gain_db: analysis.norm_gain_db,
            created_at: now,
            play_count: 0,
            last_played_at: None,
            is_favorite: false,
            favorite_order: None,
            content_rating: o.content_rating,
            loudness_profile: o.loudness_profile,
            misleading: o.misleading,
            transcript: o.transcript.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()),
            tags: facets::normalize_tags(&o.tags),
            provenance: Some(provenance),
            settings,
        })
    }

    /// Import one audio file: copy into `clips/`, decode, measure loudness, auto-trim silence
    /// (as non-destructive `start_ms`/`end_ms`), compute `norm_gain_db`, auto-tag (PRD §8.3).
    ///
    /// Files over 100 MB or 10 minutes are rejected; Opus audio fails with a hint to convert it
    /// with ffmpeg. Failures are reported in [`ImportResult::error`].
    pub fn import_file(&self, path: &Path, opts: &ImportOptions) -> ImportResult {
        self.import_with(path.display().to_string(), Payload::File(path), opts, Extras::default())
    }

    /// [`import_file`](Self::import_file) with `finish` applied before the clip is stored, so the
    /// clip is written (and announced) once: its `misleading` flag, transcript and tags (each
    /// facet listed replaces the given and auto-tagged values; an empty list clears it). Other
    /// fields of `finish` are ignored.
    pub fn import_file_with_patch(&self, path: &Path, opts: &ImportOptions, finish: &ClipPatch) -> ImportResult {
        let extras = Extras { finish: Some(finish.clone()), ..Extras::default() };
        self.import_with(path.display().to_string(), Payload::File(path), opts, extras)
    }

    /// Import from memory (`file_name_hint` gives the extension, e.g. `vine.mp3`).
    pub fn import_bytes(&self, file_name_hint: &str, bytes: &[u8], opts: &ImportOptions) -> ImportResult {
        self.import_with(file_name_hint.to_owned(), Payload::Bytes { file_name: file_name_hint, bytes }, opts, Extras::default())
    }

    /// Import raw mono samples (starter pack, recordings); stored as 16-bit WAV.
    pub fn import_samples(&self, name: &str, samples: &[f32], sample_rate: u32, opts: &ImportOptions) -> ImportResult {
        self.import_with(name.to_owned(), Payload::Samples { name, samples, sample_rate }, opts, Extras::default())
    }

    /// Install the procedural starter pack once (idempotent, keyed by `StarterSound::key`).
    /// Returns the number of clips added. Sounds the user deleted are not reinstalled.
    pub fn install_starter_pack(&self) -> Result<usize> {
        let _guard = self.starter_lock.lock();
        let installed: std::collections::HashSet<String> = self.read(|conn| {
            let mut stmt = conn.prepare_cached("SELECT key FROM meta WHERE substr(key, 1, ?2) = ?1").db()?;
            let prefix = db::META_STARTER_PREFIX;
            let rows = stmt.query_map(rusqlite::params![prefix, prefix.len() as i64], |r| r.get::<_, String>(0)).db()?;
            let keys = rows.collect::<rusqlite::Result<Vec<_>>>().db()?;
            Ok(keys.into_iter().filter_map(|k| k.strip_prefix(prefix).map(str::to_owned)).collect())
        })?;
        let mut added = 0;
        for sound in sounder_dsp::starter::starter_pack() {
            if installed.contains(sound.key) {
                continue;
            }
            let opts = ImportOptions {
                name: Some(sound.name.clone()),
                tags: sound.tags.clone(),
                trim_silence: true,
                normalize: true,
                source_id: "starter-pack".into(),
                license: License::Generated,
                attribution: None,
                auto_tag: false,
                emoji: Some(sound.emoji.clone()),
                color: Some(sound.color.clone()),
                ..ImportOptions::default()
            };
            let extras = Extras { starter_key: Some(sound.key.to_owned()), ..Extras::default() };
            let result = self.import_with(
                sound.key.to_owned(),
                Payload::Samples { name: &sound.name, samples: &sound.samples, sample_rate: sounder_model::ENGINE_SAMPLE_RATE },
                &opts,
                extras,
            );
            match result.error {
                None => added += 1,
                Some(e) => tracing::warn!(key = sound.key, error = %e, "could not install starter sound"),
            }
        }
        Ok(added)
    }
}

/// A file under a temporary name that is deleted on drop unless persisted.
struct TempFile {
    path: Option<PathBuf>,
}

impl TempFile {
    fn create(path: PathBuf, bytes: &[u8]) -> Result<Self> {
        let file = Self { path: Some(path) };
        if let Some(p) = &file.path {
            std::fs::write(p, bytes)?;
        }
        Ok(file)
    }

    fn persist(&mut self, dest: &Path) -> Result<()> {
        if let Some(p) = &self.path {
            std::fs::rename(p, dest)?;
        }
        self.path = None;
        Ok(())
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if let Some(p) = self.path.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// The oldest clip whose original has this hash.
fn duplicate_of(conn: &rusqlite::Connection, hash: &str) -> Result<Option<Clip>> {
    match db::clip_with_hash(conn, hash)? {
        Some(id) => db::load_clip(conn, &id),
        None => Ok(None),
    }
}

/// Path of a clip's original file.
pub(crate) fn original_path(clips_dir: &Path, clip: &Clip) -> Result<PathBuf> {
    clips::clip_file(clips_dir, &clip.file_name)
        .ok_or_else(|| LibraryError::Db(format!("clip {} has an invalid file name", clip.id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions() {
        assert_eq!(extension_of("a.MP3").as_deref(), Some("mp3"));
        assert_eq!(extension_of("a").as_deref(), None);
        assert_eq!(extension_of("a.tar.gz").as_deref(), Some("gz"));
        assert_eq!(extension_of("a.we!rd").as_deref(), None);
    }

    #[test]
    fn names_from_files() {
        assert_eq!(name_from_file("/x/vine_boom.mp3"), "vine boom");
        assert_eq!(name_from_file("Sad  Trombone.wav"), "Sad Trombone");
    }

    #[test]
    fn clipping_detection() {
        assert!(!has_clipping(&[0.5, 1.0, 0.5, 1.0]));
        assert!(has_clipping(&[0.5, 1.0, -1.0, 1.0, 0.2]));
    }

    #[test]
    fn hash_is_hex_sha256() {
        assert_eq!(content_hash(b"").len(), 64);
        assert_eq!(content_hash(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn stale_temp_files_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".import-c_1.wav"), b"x").unwrap();
        std::fs::write(dir.path().join("c_2.wav"), b"x").unwrap();
        remove_stale_temp_files(dir.path());
        assert!(!dir.path().join(".import-c_1.wav").exists());
        assert!(dir.path().join("c_2.wav").exists());
    }
}
