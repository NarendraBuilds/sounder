//! yt-dlp integration: argument building, progress parsing, inspection and download.
//!
//! Download command (one item, ≤ 60 s, ≤ 50 MB):
//! ```text
//! yt-dlp --ignore-config --no-playlist --playlist-items 1 --newline --no-mtime
//!        --max-filesize 50M --match-filter "!is_live & duration <=? 60" --socket-timeout 30
//!        -f "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio/best" -x --audio-format wav --ffmpeg-location <ffmpeg>
//!        -o "<tmp>/audio.%(ext)s"
//!        --print-to-file "after_move:%(filepath)s" <tmp>/sounder-file.txt
//!        --print-to-file "after_move:%(title)s" <tmp>/sounder-title.txt  -- <url>
//! ```
//! Without ffmpeg the format is `bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio[ext=mp3]/best[ext=mp4]/bestaudio/best`
//! and no conversion happens (Opus/WebM results are rejected: the library can't decode them).
//! `--print-to-file` is used instead of `--print` because `--print` implies `--quiet`, which would
//! hide the "does not pass filter" / "max-filesize" messages.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};

use crate::files::{PartGuard, audio_extension, replace_file, sanitize_stem, unique_path, unique_suffix};
use crate::process::{RunError, command, run_capture, tail_lines};
use crate::{ContentError, MAX_CLIP_SECONDS, ProgressFn, Result};

const INSPECT_TIMEOUT: Duration = Duration::from_secs(45);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const FILE_LIST: &str = "sounder-file.txt";
const TITLE_FILE: &str = "sounder-title.txt";
const FORMAT_WITH_FFMPEG: &str = "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio/best";
const FORMAT_WITHOUT_FFMPEG: &str = "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio[ext=mp3]/best[ext=mp4]/bestaudio/best";

/// Parse one line of yt-dlp output into a progress update `(fraction, message)`.
///
/// * `[download]  45.3% of ~ 3.45MiB at …` → `(Some(0.453), "Downloading… 45%")`
/// * `[download] Destination: …` → `(None, "Downloading…")`
/// * `[ExtractAudio] …` → `(None, "Converting to WAV…")`
/// * `[Merger]`, `[Fixup…]`, `[ffmpeg]`, `[VideoConvertor]` → `(None, "Post-processing…")`
/// * `[<extractor>] …: Downloading webpage` etc. → `(None, "Fetching video info…")`
///
/// Anything else → `None`.
pub fn parse_progress_line(line: &str) -> Option<(Option<f32>, String)> {
    let line = line.trim();
    let (tag, rest) = line.strip_prefix('[')?.split_once(']')?;
    let rest = rest.trim();
    match tag {
        "download" => {
            if rest.starts_with("Destination:") || rest.starts_with("Resuming download") {
                return Some((None, "Downloading…".into()));
            }
            let num: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            let after = &rest[num.len()..];
            if num.is_empty() || !after.starts_with('%') {
                return None;
            }
            let pct: f32 = num.parse().ok()?;
            let f = (pct / 100.0).clamp(0.0, 1.0);
            Some((Some(f), format!("Downloading… {}%", (f * 100.0).floor() as u32)))
        }
        "ExtractAudio" => Some((None, "Converting to WAV…".into())),
        "Merger" | "ffmpeg" | "VideoConvertor" | "FixupM4a" | "FixupM3u8" | "FixupTimestamp" | "FixupDuplicateMoov"
        | "FixupStretched" | "FixupDuration" => Some((None, "Post-processing…".into())),
        t if t.starts_with("Fixup") => Some((None, "Post-processing…".into())),
        "info" | "debug" | "MoveFiles" => None,
        _ if rest.contains("Downloading webpage")
            || rest.contains("Extracting URL")
            || rest.contains("Downloading API JSON")
            || rest.contains("Downloading m3u8")
            || rest.contains("Downloading player")
            || rest.contains("Downloading tv client config") =>
        {
            Some((None, "Fetching video info…".into()))
        }
        _ => None,
    }
}

/// Escape a literal path for yt-dlp's output-template syntax.
fn template_escape(p: &Path) -> OsString {
    OsString::from(p.to_string_lossy().replace('%', "%%"))
}

/// Arguments for a download into `tmp_dir`.
pub(crate) fn download_args(url: &str, tmp_dir: &Path, ffmpeg: Option<&Path>) -> Vec<OsString> {
    let mut a: Vec<OsString> = [
        "--ignore-config",
        "--no-playlist",
        "--playlist-items",
        "1",
        "--newline",
        "--no-mtime",
        "--max-filesize",
        "50M",
        "--match-filter",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    a.push(format!("!is_live & duration <=? {MAX_CLIP_SECONDS}").into());
    a.extend(["--socket-timeout", "30", "-f"].iter().map(OsString::from));
    match ffmpeg {
        Some(ff) => {
            a.push(FORMAT_WITH_FFMPEG.into());
            a.extend(["-x", "--audio-format", "wav", "--ffmpeg-location"].iter().map(OsString::from));
            a.push(ff.as_os_str().to_owned());
        }
        None => a.push(FORMAT_WITHOUT_FFMPEG.into()),
    }
    a.push("-o".into());
    let mut out = template_escape(tmp_dir);
    out.push(std::path::MAIN_SEPARATOR_STR);
    out.push("audio.%(ext)s");
    a.push(out);
    a.push("--print-to-file".into());
    a.push("after_move:%(filepath)s".into());
    a.push(template_escape(&tmp_dir.join(FILE_LIST)));
    a.push("--print-to-file".into());
    a.push("after_move:%(title)s".into());
    a.push(template_escape(&tmp_dir.join(TITLE_FILE)));
    a.push("--".into());
    a.push(url.into());
    a
}

/// Arguments for `inspect` (metadata only).
pub(crate) fn inspect_args(url: &str) -> Vec<OsString> {
    ["--ignore-config", "--no-playlist", "--playlist-items", "1", "--dump-single-json", "--skip-download", "--no-warnings", "--", url]
        .iter()
        .map(OsString::from)
        .collect()
}

/// Metadata from `--dump-single-json`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VideoInfo {
    /// Title.
    pub title: Option<String>,
    /// Duration in seconds, when known.
    pub duration_s: Option<f64>,
    /// yt-dlp extractor (`Youtube`, `TikTok`, `Generic` …).
    pub extractor: Option<String>,
    /// Live stream.
    pub is_live: bool,
}

/// Parse `--dump-single-json` output (playlists: the first entry).
pub fn parse_info_json(json: &str) -> Result<VideoInfo> {
    let v: Value = serde_json::from_str(json.trim()).map_err(|e| ContentError::Parse(format!("yt-dlp JSON: {e}")))?;
    let item = match v.get("_type").and_then(Value::as_str) {
        Some("playlist") => v.get("entries").and_then(Value::as_array).and_then(|e| e.first()).unwrap_or(&v),
        _ => &v,
    };
    let s = |k: &str| item.get(k).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
    Ok(VideoInfo {
        title: s("title").or_else(|| s("fulltitle")),
        duration_s: item.get("duration").and_then(Value::as_f64).filter(|d| d.is_finite() && *d >= 0.0),
        extractor: s("extractor_key").or_else(|| s("extractor")),
        is_live: item.get("is_live").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// Map yt-dlp error output to a [`ContentError`].
pub(crate) fn map_error(output: &str) -> ContentError {
    if output.contains("Unsupported URL") {
        return ContentError::Unsupported("yt-dlp can't find a video or audio track at this URL".into());
    }
    if output.contains("does not pass filter") {
        return ContentError::Unsupported(format!(
            "the clip is longer than {MAX_CLIP_SECONDS} s (or a live stream); Sounder imports up to {MAX_CLIP_SECONDS} s"
        ));
    }
    if output.contains("larger than max-filesize") {
        return ContentError::Unsupported("the file is larger than 50 MB".into());
    }
    if output.contains("Sign in to confirm") || output.contains("login required") || output.contains("Login required") || output.contains("--cookies") {
        return ContentError::ToolFailed("the site requires signing in for this video, so it can't be imported".into());
    }
    if output.contains("Private video") || output.contains("Video unavailable") || output.contains("This video is unavailable") {
        return ContentError::Unsupported("the video is private or unavailable".into());
    }
    let error_lines: String = output.lines().filter(|l| l.contains("ERROR")).collect::<Vec<_>>().join("\n");
    let msg = if error_lines.is_empty() { tail_lines(output, 2) } else { tail_lines(&error_lines, 2) };
    ContentError::ToolFailed(format!("yt-dlp: {}", if msg.is_empty() { "failed".into() } else { msg }))
}

/// Run `yt-dlp -J` for metadata.
pub(crate) async fn inspect(ytdlp: &Path, url: &str) -> Result<VideoInfo> {
    let out = run_capture(ytdlp, inspect_args(url), INSPECT_TIMEOUT).await.map_err(|e| match e {
        RunError::Spawn(e) => ContentError::ToolFailed(format!("yt-dlp couldn't start: {e}")),
        RunError::Timeout => ContentError::Network("yt-dlp timed out reading the page".into()),
    })?;
    if !out.status.success() {
        return Err(map_error(&format!("{}\n{}", out.stderr, out.stdout)));
    }
    parse_info_json(&out.stdout)
}

/// Bounded record of a stream's output plus the markers we look for.
#[derive(Default)]
struct StreamLog {
    tail: VecDeque<String>,
    filtered: bool,
    too_large: bool,
}

async fn pump<R: AsyncRead + Unpin>(reader: R, progress: Option<&ProgressFn>) -> StreamLog {
    let mut log = StreamLog::default();
    let mut reader = BufReader::new(reader);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&buf);
        for line in text.split(['\r', '\n']).map(str::trim).filter(|l| !l.is_empty()) {
            if line.contains("does not pass filter") {
                log.filtered = true;
            }
            if line.contains("larger than max-filesize") {
                log.too_large = true;
            }
            if let (Some(p), Some((f, msg))) = (progress, parse_progress_line(line)) {
                p(f, &msg);
            }
            if log.tail.len() == 40 {
                log.tail.pop_front();
            }
            log.tail.push_back(line.chars().take(500).collect());
        }
    }
    log
}

/// Pick the produced file: the path printed to `sounder-file.txt`, else the largest media file in `dir`.
async fn find_output(dir: &Path) -> Option<PathBuf> {
    if let Ok(list) = tokio::fs::read_to_string(dir.join(FILE_LIST)).await
        && let Some(p) = list.lines().map(str::trim).rfind(|l| !l.is_empty()).map(PathBuf::from)
        && p.is_file()
    {
        return Some(p);
    }
    let mut best: Option<(u64, PathBuf)> = None;
    let mut entries = tokio::fs::read_dir(dir).await.ok()?;
    while let Ok(Some(e)) = entries.next_entry().await {
        let p = e.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
        let skip = name.starts_with("sounder-")
            || [".part", ".ytdl", ".txt", ".json", ".temp", ".tmp", ".jpg", ".webp", ".png"].iter().any(|s| name.ends_with(s));
        if skip {
            continue;
        }
        if let Ok(m) = e.metadata().await
            && m.is_file()
            && best.as_ref().is_none_or(|(size, _)| m.len() > *size)
        {
            best = Some((m.len(), p));
        }
    }
    best.map(|(_, p)| p)
}

/// Download `url` with yt-dlp into `dest_dir`. Returns the file and the title.
pub(crate) async fn download(
    ytdlp: &Path,
    ffmpeg: Option<&Path>,
    url: &str,
    dest_dir: &Path,
    progress: Option<&ProgressFn>,
) -> Result<(PathBuf, Option<String>)> {
    tokio::fs::create_dir_all(dest_dir).await?;
    let tmp = dest_dir.join(format!(".sounder-ytdlp-{}", unique_suffix()));
    tokio::fs::create_dir_all(&tmp).await?;
    let _cleanup = PartGuard::new(tmp.clone());

    let mut cmd = command(ytdlp);
    cmd.args(download_args(url, &tmp, ffmpeg))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUTF8", "1");
    let mut child = cmd.spawn().map_err(|e| ContentError::ToolFailed(format!("yt-dlp couldn't start: {e}")))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    if let Some(p) = progress {
        p(None, "Starting yt-dlp…");
    }
    let run = async {
        let out_fut = async {
            match stdout {
                Some(s) => pump(s, progress).await,
                None => StreamLog::default(),
            }
        };
        let err_fut = async {
            match stderr {
                Some(s) => pump(s, None).await,
                None => StreamLog::default(),
            }
        };
        let (out, err) = tokio::join!(out_fut, err_fut);
        let status = child.wait().await;
        (out, err, status)
    };
    let (out, err, status) = match tokio::time::timeout(DOWNLOAD_TIMEOUT, run).await {
        Ok(r) => r,
        Err(_) => return Err(ContentError::ToolFailed("yt-dlp timed out".into())),
    };
    let status = status.map_err(|e| ContentError::ToolFailed(format!("yt-dlp: {e}")))?;
    let combined = err.tail.iter().chain(out.tail.iter()).cloned().collect::<Vec<_>>().join("\n");

    let produced = find_output(&tmp).await;
    let Some(file) = produced.filter(|_| status.success()) else {
        if out.filtered || err.filtered {
            return Err(map_error("does not pass filter"));
        }
        if out.too_large || err.too_large {
            return Err(map_error("larger than max-filesize"));
        }
        if status.success() {
            return Err(ContentError::ToolFailed("yt-dlp finished without producing a file".into()));
        }
        return Err(map_error(&combined));
    };

    let ext = file
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(audio_extension)
        .or_else(|| file.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()))
        .unwrap_or_else(|| "m4a".into());
    let ext = if ext == "mp4" { "m4a".to_string() } else { ext };

    let title = tokio::fs::read_to_string(tmp.join(TITLE_FILE))
        .await
        .ok()
        .and_then(|t| t.lines().map(str::trim).rfind(|l| !l.is_empty()).map(str::to_string))
        .filter(|t| t != "NA");
    let stem = sanitize_stem(title.as_deref().unwrap_or("clip"));
    let dest = unique_path(dest_dir, &stem, &ext);
    replace_file(&file, &dest).await?;
    if let Some(p) = progress {
        p(Some(1.0), "Downloaded");
    }
    Ok((dest, title))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_shape() {
        let a = download_args("https://youtu.be/x", Path::new("/tmp/100%"), None);
        let s: Vec<String> = a.iter().map(|x| x.to_string_lossy().into_owned()).collect();
        assert!(s.windows(2).any(|w| w[0] == "--match-filter" && w[1] == "!is_live & duration <=? 60"));
        assert!(s.windows(2).any(|w| w[0] == "-f" && w[1] == FORMAT_WITHOUT_FFMPEG));
        assert!(!s.contains(&"-x".to_string()));
        assert!(s.iter().any(|x| x.starts_with("/tmp/100%%") && x.ends_with("audio.%(ext)s")));
        assert_eq!(&s[s.len() - 2..], ["--", "https://youtu.be/x"]);
        let a = download_args("https://youtu.be/x", Path::new("/tmp/t"), Some(Path::new("/opt/ffmpeg")));
        let s: Vec<String> = a.iter().map(|x| x.to_string_lossy().into_owned()).collect();
        assert!(s.windows(3).any(|w| w[0] == "-x" && w[1] == "--audio-format" && w[2] == "wav"));
        assert!(s.windows(2).any(|w| w[0] == "--ffmpeg-location" && w[1] == "/opt/ffmpeg"));
        assert!(s.windows(2).any(|w| w[0] == "-f" && w[1] == FORMAT_WITH_FFMPEG));
    }

    #[test]
    fn error_mapping() {
        assert!(matches!(map_error("ERROR: Unsupported URL: https://example.com"), ContentError::Unsupported(_)));
        assert!(matches!(map_error("[download] x does not pass filter (duration <=? 60), skipping"), ContentError::Unsupported(_)));
        match map_error("WARNING: a\nERROR: [youtube] abc: boom") {
            ContentError::ToolFailed(m) => assert!(m.contains("boom")),
            e => panic!("{e:?}"),
        }
    }
}
