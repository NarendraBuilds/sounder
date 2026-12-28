//! `.sounderpack` files: a zip archive holding `pack.json` (format marker, version and the clip
//! metadata) plus the original audio of every clip under `audio/`.
//!
//! Export writes a sibling temp file and renames it over the destination, so a failed export
//! never leaves a truncated pack behind. Import treats the archive as untrusted: entry names are
//! validated, sizes are bounded before and while decompressing, and checksums are verified.

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sounder_model::{
    Clip, ClipId, ClipSettings, ContentRating, Facet, ImportOptions, ImportResult, LoudnessProfile, Provenance,
};
use zip::result::ZipError;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::import::{Extras, MAX_IMPORT_BYTES, Overrides, Payload, content_hash, extension_of, name_from_file};
use crate::{Library, LibraryError, Result, db, ids, import};

/// Name of the manifest entry.
const MANIFEST_NAME: &str = "pack.json";
/// Value of the manifest's `format` field.
const FORMAT: &str = "sounderpack";
/// Manifest version written (and the newest one understood).
const VERSION: u32 = 1;
/// Directory of the audio entries.
const AUDIO_DIR: &str = "audio/";
/// Largest manifest accepted.
const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;
/// Most clips accepted from (or written to) one pack.
const MAX_PACK_CLIPS: usize = 10_000;
/// Most zip entries accepted in one pack.
const MAX_PACK_ENTRIES: usize = 2 * MAX_PACK_CLIPS + 16;
/// Extensions of uncompressed formats worth deflating.
const DEFLATE_EXTENSIONS: &[&str] = &["wav", "wave", "aif", "aiff", "aifc", "caf"];

/// `pack.json`. Clip entries are parsed one by one so a bad entry only fails that clip.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    format: String,
    version: u32,
    #[serde(default)]
    exported_at: i64,
    #[serde(default)]
    clips: Vec<serde_json::Value>,
}

/// One clip in `pack.json`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PackClip {
    /// Id in the exporting library (informational; imports always get new ids).
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    /// Entry name of the audio, `audio/<file>`.
    file: String,
    /// Lowercase hex SHA-256 of the audio entry.
    #[serde(default)]
    sha256: Option<String>,
    /// Facet name -> values. Unknown facets are ignored on import.
    #[serde(default)]
    tags: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    settings: ClipSettings,
    #[serde(default)]
    content_rating: ContentRating,
    #[serde(default)]
    loudness_profile: LoudnessProfile,
    #[serde(default)]
    misleading: bool,
    #[serde(default)]
    transcript: Option<String>,
    #[serde(default)]
    provenance: Option<Provenance>,
    /// Rendered duration in the exporting library (informational).
    #[serde(default)]
    duration_ms: u32,
}

/// Map a zip failure onto the library's error type.
fn zip_error(context: &str, e: ZipError) -> LibraryError {
    match e {
        ZipError::Io(io) => LibraryError::Io(io),
        other => LibraryError::Invalid(format!("{context}: {other}")),
    }
}

/// Whether an audio file is worth deflating.
fn compression_for(file_name: &str) -> CompressionMethod {
    match extension_of(file_name) {
        Some(ext) if DEFLATE_EXTENSIONS.contains(&ext.as_str()) => CompressionMethod::Deflated,
        _ => CompressionMethod::Stored,
    }
}

/// The file part of a safe `audio/<file>` entry name.
fn audio_file_name(entry: &str) -> Option<&str> {
    let name = entry.strip_prefix(AUDIO_DIR)?;
    let plausible = !name.is_empty()
        && name.len() <= 255
        && !name.starts_with('.')
        && !name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*'));
    (plausible && Path::new(name).file_name().is_some_and(|f| f == name)).then_some(name)
}

/// Read at most `limit` bytes; `None` when the reader holds more.
fn read_bounded(reader: impl Read, limit: u64, size_hint: u64) -> std::io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::with_capacity(size_hint.min(limit) as usize);
    reader.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= limit).then_some(bytes))
}

/// Deletes the in-progress export on drop unless it was renamed into place.
struct PendingFile(Option<PathBuf>);

impl Drop for PendingFile {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Temp path next to `dest` (same directory, so the final rename is atomic).
fn temp_path_for(dest: &Path) -> Result<PathBuf> {
    let file_name = dest
        .file_name()
        .and_then(|f| f.to_str())
        .ok_or_else(|| LibraryError::Invalid(format!("{} is not a file path", dest.display())))?;
    if dest.is_dir() {
        return Err(LibraryError::Invalid(format!("{} is a directory", dest.display())));
    }
    Ok(dest.with_file_name(format!(".{file_name}.{}.tmp", uuid::Uuid::new_v4().simple())))
}

/// Write `clips` (with their audio from `clips_dir`) as a pack into `out`.
fn write_pack<W: Write + Seek>(out: W, clips: &[Clip], clips_dir: &Path) -> Result<W> {
    let mut zip = ZipWriter::new(out);
    let mut entries = Vec::with_capacity(clips.len());
    for clip in clips {
        let path = import::original_path(clips_dir, clip)?;
        let bytes = std::fs::read(&path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => LibraryError::NotFound(format!("audio file of clip {} is missing", clip.id)),
            _ => LibraryError::Io(e),
        })?;
        let entry = format!("{AUDIO_DIR}{}", clip.file_name);
        let options = SimpleFileOptions::default().compression_method(compression_for(&clip.file_name));
        zip.start_file(entry.as_str(), options).map_err(|e| zip_error("could not write pack", e))?;
        zip.write_all(&bytes)?;
        let tags = clip
            .tags
            .iter()
            .filter(|(facet, values)| !facet.is_derived() && !values.is_empty())
            .map(|(facet, values)| (facet.key().to_owned(), values.clone()))
            .collect();
        entries.push(PackClip {
            id: clip.id.clone(),
            name: clip.name.clone(),
            file: entry,
            sha256: Some(content_hash(&bytes)),
            tags,
            settings: clip.settings.clone(),
            content_rating: clip.content_rating,
            loudness_profile: clip.loudness_profile,
            misleading: clip.misleading,
            transcript: clip.transcript.clone(),
            provenance: clip.provenance.clone(),
            duration_ms: clip.duration_ms,
        });
    }
    let clips_json = entries
        .iter()
        .map(serde_json::to_value)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| LibraryError::Invalid(format!("could not serialize pack manifest: {e}")))?;
    let manifest = Manifest { format: FORMAT.to_owned(), version: VERSION, exported_at: ids::now_ms(), clips: clips_json };
    let json = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| LibraryError::Invalid(format!("could not serialize pack manifest: {e}")))?;
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    zip.start_file(MANIFEST_NAME, options).map_err(|e| zip_error("could not write pack", e))?;
    zip.write_all(&json)?;
    zip.finish().map_err(|e| zip_error("could not write pack", e))
}

/// Read and validate `pack.json`.
fn read_manifest<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Result<Manifest> {
    let entry = match archive.by_name(MANIFEST_NAME) {
        Ok(entry) => entry,
        Err(ZipError::FileNotFound) => {
            return Err(LibraryError::Invalid("not a sounderpack: pack.json is missing".into()));
        }
        Err(e) => return Err(zip_error("could not read pack.json", e)),
    };
    if entry.size() > MAX_MANIFEST_BYTES {
        return Err(LibraryError::Invalid("pack.json is too large".into()));
    }
    let size = entry.size();
    let bytes = read_bounded(entry, MAX_MANIFEST_BYTES, size)?
        .ok_or_else(|| LibraryError::Invalid("pack.json is too large".into()))?;
    let manifest: Manifest = serde_json::from_slice(&bytes)
        .map_err(|e| LibraryError::Invalid(format!("not a sounderpack: invalid pack.json ({e})")))?;
    if manifest.format != FORMAT {
        return Err(LibraryError::Invalid(format!("not a sounderpack (format {:?})", manifest.format)));
    }
    if manifest.version == 0 || manifest.version > VERSION {
        return Err(LibraryError::Invalid(format!(
            "pack version {} is not supported (this version of Sounder reads version {VERSION}); update Sounder",
            manifest.version
        )));
    }
    if manifest.clips.len() > MAX_PACK_CLIPS {
        return Err(LibraryError::Invalid(format!("pack has more than {MAX_PACK_CLIPS} clips")));
    }
    Ok(manifest)
}

/// Read one audio entry (bounded, checksum verified).
fn read_audio<R: Read + Seek>(archive: &mut ZipArchive<R>, entry_name: &str, sha256: Option<&str>) -> Result<Vec<u8>> {
    let entry = match archive.by_name(entry_name) {
        Ok(entry) => entry,
        Err(ZipError::FileNotFound) => {
            return Err(LibraryError::Invalid(format!("{entry_name} is missing from the pack")));
        }
        Err(e) => return Err(zip_error(&format!("could not read {entry_name}"), e)),
    };
    let too_large = || LibraryError::Invalid(format!("{entry_name} is larger than {} MB", MAX_IMPORT_BYTES / (1024 * 1024)));
    if entry.is_dir() {
        return Err(LibraryError::Invalid(format!("{entry_name} is not a file")));
    }
    if entry.size() > MAX_IMPORT_BYTES {
        return Err(too_large());
    }
    let size = entry.size();
    let bytes = read_bounded(entry, MAX_IMPORT_BYTES, size)?.ok_or_else(too_large)?;
    if let Some(expected) = sha256.map(str::trim).filter(|s| !s.is_empty())
        && !expected.eq_ignore_ascii_case(&content_hash(&bytes))
    {
        return Err(LibraryError::Invalid(format!("checksum mismatch for {entry_name} (the pack is corrupt)")));
    }
    Ok(bytes)
}

/// Facet tags from the manifest; unknown or derived facets become warnings.
fn parse_tags(raw: &BTreeMap<String, Vec<String>>, warnings: &mut Vec<String>) -> BTreeMap<Facet, Vec<String>> {
    let mut tags = BTreeMap::new();
    for (name, values) in raw {
        match Facet::from_key(name) {
            Some(facet) if !facet.is_derived() => {
                tags.insert(facet, values.clone());
            }
            Some(_) => {}
            None => warnings.push(format!("unknown tag facet {name:?} ignored")),
        }
    }
    tags
}

impl Library {
    /// Write a `.sounderpack` (zip: `pack.json` manifest with clip metadata + original audio files).
    ///
    /// Duplicate ids are exported once. Fails with `Invalid` for an empty selection and `NotFound`
    /// when a clip (or its audio file) does not exist; the destination is only replaced once the
    /// whole pack was written.
    pub fn export_pack(&self, ids: &[ClipId], dest: &Path) -> Result<()> {
        if ids.is_empty() {
            return Err(LibraryError::Invalid("no clips selected for export".into()));
        }
        let mut seen = HashSet::new();
        let unique: Vec<&ClipId> = ids.iter().filter(|id| seen.insert(id.as_str())).collect();
        if unique.len() > MAX_PACK_CLIPS {
            return Err(LibraryError::Invalid(format!("a pack holds at most {MAX_PACK_CLIPS} clips")));
        }
        let clips = self.read(|conn| unique.iter().map(|id| db::require_clip(conn, id)).collect::<Result<Vec<_>>>())?;

        let temp = temp_path_for(dest)?;
        let file = File::create(&temp)?;
        let mut pending = PendingFile(Some(temp.clone()));
        let writer = write_pack(BufWriter::new(file), &clips, &self.clips_dir())?;
        let file = writer.into_inner().map_err(|e| LibraryError::Io(e.into_error()))?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, dest)?;
        pending.0 = None;
        Ok(())
    }

    /// Import every clip of a `.sounderpack`. Clip metadata (name, tags, settings, ratings,
    /// provenance) comes from the manifest; loudness is re-measured. Audio that is already in the
    /// library is not imported again: its result carries the existing clip and a `skipped:`
    /// warning. Per-clip failures (missing entry, checksum mismatch, undecodable audio) are
    /// reported in that clip's [`ImportResult::error`]; an unreadable archive or manifest (or a
    /// manifest version newer than this build understands) fails the whole call.
    pub fn import_pack(&self, path: &Path) -> Result<Vec<ImportResult>> {
        let file = File::open(path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => LibraryError::NotFound(format!("pack {}", path.display())),
            _ => LibraryError::Io(e),
        })?;
        let mut archive =
            ZipArchive::new(BufReader::new(file)).map_err(|e| zip_error("not a sounderpack (unreadable zip)", e))?;
        if archive.len() > MAX_PACK_ENTRIES {
            return Err(LibraryError::Invalid(format!("pack has too many entries ({})", archive.len())));
        }
        let manifest = read_manifest(&mut archive)?;
        let opts = ImportOptions { trim_silence: false, normalize: true, auto_tag: false, ..ImportOptions::default() };

        let mut results = Vec::with_capacity(manifest.clips.len());
        for (index, value) in manifest.clips.into_iter().enumerate() {
            let label = value.get("name").and_then(|n| n.as_str()).filter(|n| !n.trim().is_empty());
            let input = match label {
                Some(name) => format!("{}#{}", path.display(), name.trim()),
                None => format!("{}#{}", path.display(), index + 1),
            };
            let fail = |input: String, error: String| ImportResult { input, clip: None, error: Some(error), warnings: Vec::new() };
            let entry: PackClip = match serde_json::from_value(value) {
                Ok(entry) => entry,
                Err(e) => {
                    results.push(fail(input, format!("invalid clip entry in pack.json: {e}")));
                    continue;
                }
            };
            let Some(file_name) = audio_file_name(&entry.file) else {
                results.push(fail(input, format!("invalid audio entry name {:?}", entry.file)));
                continue;
            };
            let bytes = match read_audio(&mut archive, &entry.file, entry.sha256.as_deref()) {
                Ok(bytes) => bytes,
                Err(e) => {
                    results.push(fail(input, e.to_string()));
                    continue;
                }
            };
            let mut warnings = Vec::new();
            let name = if entry.name.trim().is_empty() { name_from_file(file_name) } else { entry.name };
            let overrides = Overrides {
                name,
                tags: parse_tags(&entry.tags, &mut warnings),
                settings: entry.settings,
                content_rating: entry.content_rating,
                loudness_profile: entry.loudness_profile,
                misleading: entry.misleading,
                transcript: entry.transcript,
                provenance: entry.provenance,
            };
            let extras = Extras { overrides: Some(overrides), skip_duplicates: true, ..Extras::default() };
            let mut result = self.import_with(input, Payload::Bytes { file_name, bytes: &bytes }, &opts, extras);
            if result.clip.is_some() {
                result.warnings.extend(warnings);
            }
            results.push(result);
        }
        Ok(results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_entry_names_are_validated() {
        assert_eq!(audio_file_name("audio/c_1.wav"), Some("c_1.wav"));
        assert_eq!(audio_file_name("audio/../x.wav"), None);
        assert_eq!(audio_file_name("audio/a/b.wav"), None);
        assert_eq!(audio_file_name("audio/a\\b.wav"), None);
        assert_eq!(audio_file_name("audio/.hidden"), None);
        assert_eq!(audio_file_name("audio/"), None);
        assert_eq!(audio_file_name("c_1.wav"), None);
        assert_eq!(audio_file_name("/audio/c_1.wav"), None);
        assert_eq!(audio_file_name("audio/C:x.wav"), None);
    }

    #[test]
    fn manifest_tags_are_parsed() {
        let mut raw = BTreeMap::new();
        raw.insert("agent".to_owned(), vec!["jett".to_owned()]);
        raw.insert("length".to_owned(), vec!["long".to_owned()]);
        raw.insert("noSuchFacet".to_owned(), vec!["x".to_owned()]);
        let mut warnings = Vec::new();
        let tags = parse_tags(&raw, &mut warnings);
        assert_eq!(tags.len(), 1, "derived and unknown facets are dropped");
        assert_eq!(tags[&Facet::Agent], vec!["jett".to_owned()]);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn compression_choice() {
        assert_eq!(compression_for("a.wav"), CompressionMethod::Deflated);
        assert_eq!(compression_for("a.AIFF"), CompressionMethod::Deflated);
        assert_eq!(compression_for("a.mp3"), CompressionMethod::Stored);
        assert_eq!(compression_for("a"), CompressionMethod::Stored);
    }

    #[test]
    fn bounded_reads() {
        assert_eq!(read_bounded(&b"abc"[..], 3, 3).unwrap(), Some(b"abc".to_vec()));
        assert_eq!(read_bounded(&b"abcd"[..], 3, 0).unwrap(), None);
    }

    #[test]
    fn temp_path_is_a_sibling() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("my.sounderpack");
        let temp = temp_path_for(&dest).unwrap();
        assert_eq!(temp.parent(), Some(dir.path()));
        assert!(temp.file_name().unwrap().to_string_lossy().starts_with(".my.sounderpack."));
        assert!(temp_path_for(dir.path()).is_err());
    }
}
