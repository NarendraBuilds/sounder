//! File-name, path and file-type helpers.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Audio file extensions the importers accept as "direct" links.
pub(crate) const AUDIO_EXTENSIONS: &[&str] =
    &["mp3", "wav", "ogg", "oga", "flac", "m4a", "aac", "opus", "weba", "webm", "aif", "aiff"];

/// Unix epoch milliseconds.
pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// A process-unique suffix for temporary names.
pub(crate) fn unique_suffix() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    format!("{}-{nanos:09}-{n}", std::process::id())
}

/// Deletes a partially written file (or a temporary directory) when dropped, unless disarmed
/// with [`PartGuard::disarm`].
pub(crate) struct PartGuard(Option<PathBuf>);

impl PartGuard {
    /// Guard `path`.
    pub(crate) fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }
    /// Keep the file.
    pub(crate) fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for PartGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            if p.is_dir() {
                let _ = std::fs::remove_dir_all(p);
            } else {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

/// Rename `from` to `to`, replacing an existing `to` (Windows refuses plain renames over files).
pub(crate) async fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    match tokio::fs::rename(from, to).await {
        Ok(()) => Ok(()),
        Err(first) => {
            if tokio::fs::metadata(to).await.is_err() {
                return Err(first);
            }
            tokio::fs::remove_file(to).await?;
            tokio::fs::rename(from, to).await
        }
    }
}

/// Write `bytes` to `path` via a temporary sibling + rename.
pub(crate) async fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("tmp-{}", unique_suffix()));
    let mut guard = PartGuard::new(tmp.clone());
    tokio::fs::write(&tmp, bytes).await?;
    replace_file(&tmp, path).await?;
    guard.disarm();
    Ok(())
}

/// Decode `%XX` escapes (invalid escapes are kept literally; invalid UTF-8 is replaced).
pub(crate) fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Lower-cased extension of a file name, if any.
pub(crate) fn extension_of(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    if stem.is_empty() || ext.is_empty() || ext.len() > 5 {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

/// The audio extension of a URL path segment (`vine-boom.mp3` → `mp3`).
pub(crate) fn audio_extension(segment: &str) -> Option<String> {
    extension_of(segment).filter(|e| AUDIO_EXTENSIONS.contains(&e.as_str()))
}

/// Human-readable title from a file name: decoded, extension dropped, `-`/`_` → spaces.
pub(crate) fn title_from_file_name(segment: &str) -> Option<String> {
    let decoded = percent_decode(segment);
    let stem = match decoded.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 5 => stem.to_string(),
        _ => decoded,
    };
    let title: String = stem.replace(['-', '_', '+'], " ").split_whitespace().collect::<Vec<_>>().join(" ");
    (!title.is_empty()).then_some(title)
}

/// File-system-safe stem: lowercase ASCII alphanumerics, every other run of characters becomes
/// one `-`; max 60 chars, never empty or a reserved Windows device name.
pub(crate) fn sanitize_stem(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 60 {
            break;
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        return "clip".into();
    }
    const RESERVED: &[&str] = &[
        "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1",
        "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    ];
    if RESERVED.contains(&out.as_str()) { format!("{out}-clip") } else { out }
}

/// `dir/stem.ext`, or `dir/stem-2.ext`, `dir/stem-3.ext` … if taken.
pub(crate) fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{ext}"));
    if !first.exists() {
        return first;
    }
    for n in 2..10_000 {
        let p = dir.join(format!("{stem}-{n}.{ext}"));
        if !p.exists() {
            return p;
        }
    }
    dir.join(format!("{stem}-{}.{ext}", unique_suffix()))
}

/// Recognise an audio container from its first bytes. Returns the file extension to use.
pub(crate) fn sniff_audio(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"ID3") {
        return Some("mp3");
    }
    if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WAVE" {
        return Some("wav");
    }
    if head.starts_with(b"OggS") {
        return Some(if contains(head, b"OpusHead") { "opus" } else { "ogg" });
    }
    if head.starts_with(b"fLaC") {
        return Some("flac");
    }
    if head.len() >= 8 && &head[4..8] == b"ftyp" {
        return Some("m4a");
    }
    if head.len() >= 12 && &head[0..4] == b"FORM" && (&head[8..12] == b"AIFF" || &head[8..12] == b"AIFC") {
        return Some("aiff");
    }
    if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return Some("webm");
    }
    if head.len() >= 2 && head[0] == 0xFF {
        if head[1] & 0xF6 == 0xF0 {
            return Some("aac"); // ADTS
        }
        if head[1] & 0xE0 == 0xE0 {
            return Some("mp3"); // MPEG audio frame sync
        }
    }
    None
}

/// Does the data look like an HTML/XML/JSON document rather than audio?
pub(crate) fn looks_like_text_document(head: &[u8]) -> bool {
    let start: Vec<u8> = head.iter().copied().skip_while(|b| b.is_ascii_whitespace()).take(15).collect();
    let lower = start.to_ascii_lowercase();
    lower.starts_with(b"<!doctype") || lower.starts_with(b"<html") || lower.starts_with(b"<?xml") || lower.starts_with(b"{")
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Read the first bytes of a file (for sniffing).
pub(crate) async fn read_head(path: &Path, n: usize) -> std::io::Result<Vec<u8>> {
    use tokio::io::AsyncReadExt;
    let mut f = tokio::fs::File::open(path).await?;
    let mut buf = vec![0u8; n];
    let mut filled = 0;
    while filled < n {
        let read = f.read(&mut buf[filled..]).await?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    buf.truncate(filled);
    Ok(buf)
}

/// Extension for a `Content-Type` essence.
pub(crate) fn extension_for_mime(mime: &str) -> Option<&'static str> {
    Some(match mime {
        "audio/mpeg" | "audio/mp3" | "audio/mpeg3" | "audio/x-mpeg" | "audio/x-mp3" => "mp3",
        "audio/wav" | "audio/x-wav" | "audio/wave" | "audio/vnd.wave" => "wav",
        "audio/ogg" | "application/ogg" | "audio/vorbis" => "ogg",
        "audio/opus" => "opus",
        "audio/flac" | "audio/x-flac" => "flac",
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" | "video/mp4" => "m4a",
        "audio/aac" | "audio/x-aac" | "audio/aacp" => "aac",
        "audio/webm" | "video/webm" => "webm",
        "audio/aiff" | "audio/x-aiff" => "aiff",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stems_are_safe() {
        assert_eq!(sanitize_stem("VINE BOOM SOUND!!"), "vine-boom-sound");
        assert_eq!(sanitize_stem("../../etc/passwd"), "etc-passwd");
        assert_eq!(sanitize_stem("CON"), "con-clip");
        assert_eq!(sanitize_stem("ये है"), "clip");
        assert!(sanitize_stem(&"a".repeat(200)).len() <= 60);
    }

    #[test]
    fn unique_paths_increment() {
        let dir = tempfile::tempdir().unwrap();
        let p1 = unique_path(dir.path(), "x", "mp3");
        std::fs::write(&p1, b"1").unwrap();
        let p2 = unique_path(dir.path(), "x", "mp3");
        assert_eq!(p2.file_name().unwrap(), "x-2.mp3");
    }

    #[test]
    fn sniffing() {
        assert_eq!(sniff_audio(b"ID3\x04\0\0"), Some("mp3"));
        assert_eq!(sniff_audio(&[0xFF, 0xFB, 0x90, 0x00]), Some("mp3"));
        assert_eq!(sniff_audio(&[0xFF, 0xF1, 0x50, 0x80]), Some("aac"));
        assert_eq!(sniff_audio(b"RIFF\x24\0\0\0WAVEfmt "), Some("wav"));
        assert_eq!(sniff_audio(b"OggS\0\x02\0\0\0\0\0\0\0\0\x01\x13OpusHead"), Some("opus"));
        assert_eq!(sniff_audio(b"OggS\0\x02\0\0\0\0\0\0\0\0\x01\x1e\x01vorbis"), Some("ogg"));
        assert_eq!(sniff_audio(b"\0\0\0\x20ftypM4A "), Some("m4a"));
        assert_eq!(sniff_audio(b"<!DOCTYPE html>"), None);
        assert!(looks_like_text_document(b"  <!DOCTYPE html><html>"));
        assert!(!looks_like_text_document(b"ID3"));
    }

    #[test]
    fn names_and_titles() {
        assert_eq!(percent_decode("sad%20violin%2"), "sad violin%2");
        assert_eq!(percent_decode("%E0%A4%B9"), "ह");
        assert_eq!(title_from_file_name("sad_violin-remix.mp3").as_deref(), Some("sad violin remix"));
        assert_eq!(title_from_file_name("Moye%20Moye.ogg").as_deref(), Some("Moye Moye"));
        assert_eq!(audio_extension("x.MP3").as_deref(), Some("mp3"));
        assert_eq!(audio_extension("watch"), None);
        assert_eq!(audio_extension(".mp3"), None);
    }
}
