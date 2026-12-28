//! Helper tools: locate yt-dlp / ffmpeg / whisper.cpp, report versions, install yt-dlp.
//!
//! Lookup order: configured path (a file, or a directory to search) → `tools_dir` and
//! `tools_dir/bin` → each `PATH` entry. On Unix a candidate must be an executable file.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};
use sounder_model::{ToolInfo, ToolStatus};

use crate::files::{PartGuard, replace_file, unique_suffix};
use crate::process::run_capture;
use crate::{ContentError, ContentService, Result, ToolPaths, http};

const VERSION_TIMEOUT: Duration = Duration::from_secs(15);
const RELEASE_API_TIMEOUT: Duration = Duration::from_secs(20);
const BINARY_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Largest yt-dlp binary accepted (the Windows exe is ~18 MB).
const MAX_BINARY_BYTES: u64 = 200 * 1024 * 1024;
const SUMS_ASSET: &str = "SHA2-256SUMS";

/// External tool kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    YtDlp,
    Ffmpeg,
    WhisperCli,
}

impl Tool {
    /// Executable names, most specific first.
    fn names(self) -> &'static [&'static str] {
        match self {
            Tool::YtDlp if cfg!(windows) => &["yt-dlp.exe", "yt-dlp_x86.exe", "yt-dlp_arm64.exe"],
            Tool::YtDlp => &["yt-dlp", "yt-dlp_macos", "yt-dlp_linux", "yt-dlp_linux_aarch64"],
            Tool::Ffmpeg if cfg!(windows) => &["ffmpeg.exe"],
            Tool::Ffmpeg => &["ffmpeg"],
            Tool::WhisperCli if cfg!(windows) => &["whisper-cli.exe", "whisper-cpp.exe"],
            Tool::WhisperCli => &["whisper-cli", "whisper-cpp"],
        }
    }
}

fn is_executable(p: &Path) -> bool {
    match std::fs::metadata(p) {
        Ok(m) if m.is_file() => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                m.permissions().mode() & 0o111 != 0
            }
            #[cfg(not(unix))]
            {
                true
            }
        }
        _ => false,
    }
}

fn search_dir(tool: Tool, dir: &Path) -> Option<PathBuf> {
    tool.names().iter().map(|n| dir.join(n)).find(|p| is_executable(p))
}

/// Locate a tool. A configured path that doesn't exist falls back to auto-detection.
pub(crate) fn find_tool(tool: Tool, configured: Option<&Path>, tools_dir: &Path, path_var: Option<&OsStr>) -> Option<PathBuf> {
    if let Some(c) = configured.filter(|p| !p.as_os_str().is_empty()) {
        if c.is_file() {
            return Some(c.to_path_buf());
        }
        if c.is_dir()
            && let Some(p) = search_dir(tool, c).or_else(|| search_dir(tool, &c.join("bin")))
        {
            return Some(p);
        }
        tracing::warn!("configured {tool:?} path {} not usable; auto-detecting", c.display());
    }
    search_dir(tool, tools_dir)
        .or_else(|| search_dir(tool, &tools_dir.join("bin")))
        .or_else(|| path_var.and_then(|pv| std::env::split_paths(pv).find_map(|d| search_dir(tool, &d))))
}

/// Locate a whisper.cpp ggml model: the configured file, else the first `ggml-*.bin` (by name)
/// in `tools_dir/models` or `tools_dir`.
pub(crate) fn find_whisper_model(configured: Option<&Path>, tools_dir: &Path) -> Option<PathBuf> {
    if let Some(c) = configured.filter(|p| p.is_file()) {
        return Some(c.to_path_buf());
    }
    for dir in [tools_dir.join("models"), tools_dir.to_path_buf()] {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut models: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.is_file()
                    && p.file_name().and_then(OsStr::to_str).is_some_and(|n| n.starts_with("ggml-") && n.ends_with(".bin"))
            })
            .collect();
        models.sort();
        if let Some(m) = models.into_iter().next() {
            return Some(m);
        }
    }
    None
}

/// Run the tool's version command. `Some(version)` when it ran successfully.
async fn tool_version(tool: Tool, path: &Path) -> Option<String> {
    let arg = match tool {
        Tool::YtDlp => "--version",
        Tool::Ffmpeg => "-version",
        Tool::WhisperCli => return None,
    };
    let out = run_capture(path, [arg], VERSION_TIMEOUT).await.ok()?;
    if !out.status.success() {
        return None;
    }
    let first = out.stdout.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string();
    Some(match tool {
        Tool::Ffmpeg => parse_ffmpeg_version(&first).unwrap_or(first),
        _ => first,
    })
}

/// `ffmpeg version 7.1.1 Copyright …` → `7.1.1`.
pub(crate) fn parse_ffmpeg_version(line: &str) -> Option<String> {
    let rest = line.trim().strip_prefix("ffmpeg version ")?;
    rest.split_whitespace().next().map(str::to_string)
}

/// Release asset to install for this OS/arch.
pub(crate) fn ytdlp_asset_name() -> &'static str {
    if cfg!(windows) {
        if cfg!(target_arch = "aarch64") {
            "yt-dlp_arm64.exe"
        } else if cfg!(target_arch = "x86") {
            "yt-dlp_x86.exe"
        } else {
            "yt-dlp.exe"
        }
    } else if cfg!(target_os = "macos") {
        "yt-dlp_macos"
    } else if cfg!(target_os = "linux") {
        if cfg!(target_arch = "aarch64") { "yt-dlp_linux_aarch64" } else { "yt-dlp_linux" }
    } else {
        "yt-dlp"
    }
}

/// File name of the managed copy in `tools_dir`.
fn installed_name() -> &'static str {
    if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" }
}

/// Find `name`'s hash in a `sha256sum`-style file (`<hex>  <name>` / `<hex> *<name>`).
pub(crate) fn parse_sha256_sums(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hex = parts.next()?;
        let file = parts.next()?.trim_start_matches('*');
        (file == name && is_sha256_hex(hex)).then(|| hex.to_ascii_lowercase())
    })
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

#[derive(Debug, Deserialize)]
struct Release {
    #[serde(default)]
    tag_name: Option<String>,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    /// `sha256:<hex>` (GitHub computes it for newer uploads).
    #[serde(default)]
    digest: Option<String>,
}

fn http_url(s: &str) -> Result<url::Url> {
    match url::Url::parse(s) {
        Ok(u) if matches!(u.scheme(), "https" | "http") => Ok(u),
        _ => Err(ContentError::ToolFailed(format!("invalid download URL in release: {s}"))),
    }
}

impl ContentService {
    /// Locate a tool with this service's `tools_dir` and `PATH`.
    pub(crate) fn locate(&self, tool: Tool, configured: Option<&Path>) -> Option<PathBuf> {
        find_tool(tool, configured, &self.config.tools_dir, self.search_path.as_deref())
    }

    pub(crate) async fn tool_status_impl(&self, tools: &ToolPaths) -> ToolStatus {
        let ytdlp = self.locate(Tool::YtDlp, tools.ytdlp.as_deref());
        let ffmpeg = self.locate(Tool::Ffmpeg, tools.ffmpeg.as_deref());
        let whisper = self.locate(Tool::WhisperCli, tools.whisper_cli.as_deref());
        let model = find_whisper_model(tools.whisper_model.as_deref(), &self.config.tools_dir);

        let probe = |tool: Tool, path: Option<PathBuf>, installable: bool| async move {
            match path {
                Some(p) => {
                    let version = tool_version(tool, &p).await;
                    ToolInfo { found: version.is_some(), path: Some(p.display().to_string()), version, installable }
                }
                None => ToolInfo { found: false, path: None, version: None, installable },
            }
        };
        let (ytdlp, ffmpeg) = tokio::join!(probe(Tool::YtDlp, ytdlp, true), probe(Tool::Ffmpeg, ffmpeg, false));
        let whisper = ToolInfo {
            found: whisper.is_some() && model.is_some(),
            path: whisper.map(|p| p.display().to_string()),
            version: None,
            installable: false,
        };
        ToolStatus { ytdlp, ffmpeg, whisper }
    }

    pub(crate) async fn install_ytdlp_impl(&self) -> Result<PathBuf> {
        let api = self.endpoints.ytdlp_latest_release.clone();
        let text = http::get_text(&self.client, &api, 1024 * 1024, RELEASE_API_TIMEOUT, &[("Accept", "application/vnd.github+json")])
            .await
            .map_err(|e| ContentError::ToolFailed(format!("couldn't read the yt-dlp release info: {e}")))?;
        let release: Release =
            serde_json::from_str(&text).map_err(|e| ContentError::ToolFailed(format!("unexpected yt-dlp release info: {e}")))?;
        let wanted = ytdlp_asset_name();
        let asset = release
            .assets
            .iter()
            .find(|a| a.name == wanted)
            .ok_or_else(|| ContentError::ToolFailed(format!("the latest yt-dlp release has no {wanted} download")))?;

        // Expected hash: SHA2-256SUMS, cross-checked with GitHub's asset digest when present.
        let api_digest = asset
            .digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
            .filter(|h| is_sha256_hex(h))
            .map(str::to_ascii_lowercase);
        let sums_digest = match release.assets.iter().find(|a| a.name == SUMS_ASSET) {
            Some(sums) => {
                let text = http::get_text(&self.client, http_url(&sums.browser_download_url)?.as_str(), 64 * 1024, RELEASE_API_TIMEOUT, &[])
                    .await
                    .map_err(|e| ContentError::ToolFailed(format!("couldn't download {SUMS_ASSET}: {e}")))?;
                Some(
                    parse_sha256_sums(&text, wanted)
                        .ok_or_else(|| ContentError::ToolFailed(format!("{SUMS_ASSET} has no entry for {wanted}")))?,
                )
            }
            None => None,
        };
        let expected = match (sums_digest, api_digest) {
            (Some(s), Some(a)) if s != a => {
                return Err(ContentError::ToolFailed("yt-dlp checksums disagree (SHA2-256SUMS vs GitHub digest)".into()));
            }
            (Some(s), _) => s,
            (None, Some(a)) => a,
            (None, None) => return Err(ContentError::ToolFailed("the yt-dlp release publishes no checksum".into())),
        };

        tokio::fs::create_dir_all(&self.config.tools_dir).await?;
        let final_path = self.config.tools_dir.join(installed_name());
        let tmp = self.config.tools_dir.join(format!("{}.download-{}", installed_name(), unique_suffix()));
        let mut guard = PartGuard::new(tmp.clone());
        let url = http_url(&asset.browser_download_url)?;
        let actual = match tokio::time::timeout(BINARY_TIMEOUT, self.download_hashed(url, &tmp)).await {
            Ok(res) => res?,
            Err(_) => return Err(ContentError::Network("yt-dlp download timed out".into())),
        };
        if actual != expected {
            return Err(ContentError::ToolFailed(format!("yt-dlp checksum mismatch (expected {expected}, got {actual})")));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tokio::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).await?;
        }
        replace_file(&tmp, &final_path)
            .await
            .map_err(|e| ContentError::ToolFailed(format!("couldn't replace {} (is yt-dlp running?): {e}", final_path.display())))?;
        guard.disarm();
        tracing::info!("installed yt-dlp {} to {}", release.tag_name.as_deref().unwrap_or("?"), final_path.display());
        Ok(final_path)
    }

    /// Stream `url` to `dest`, returning the SHA-256 (hex).
    async fn download_hashed(&self, url: url::Url, dest: &Path) -> Result<String> {
        use tokio::io::AsyncWriteExt;
        let mut resp = self.client.get(url).send().await.map_err(http::net_error)?;
        if !resp.status().is_success() {
            return Err(http::status_error(&resp));
        }
        if resp.content_length().is_some_and(|n| n > MAX_BINARY_BYTES) {
            return Err(ContentError::ToolFailed("yt-dlp download is unexpectedly large".into()));
        }
        let mut file = tokio::fs::File::create(dest).await?;
        let mut hasher = Sha256::new();
        let mut total = 0u64;
        while let Some(chunk) = resp.chunk().await.map_err(http::net_error)? {
            total += chunk.len() as u64;
            if total > MAX_BINARY_BYTES {
                return Err(ContentError::ToolFailed("yt-dlp download is unexpectedly large".into()));
            }
            hasher.update(&chunk);
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        Ok(hex(&hasher.finalize()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_parsing() {
        let h = "a".repeat(64);
        let text = format!("{h}  yt-dlp\n{}  yt-dlp.exe\nzz  bad\n{} *yt-dlp_macos\n", "B".repeat(64), "c".repeat(64));
        assert_eq!(parse_sha256_sums(&text, "yt-dlp"), Some(h));
        assert_eq!(parse_sha256_sums(&text, "yt-dlp.exe"), Some("b".repeat(64)));
        assert_eq!(parse_sha256_sums(&text, "yt-dlp_macos"), Some("c".repeat(64)));
        assert_eq!(parse_sha256_sums(&text, "bad"), None);
        assert_eq!(parse_sha256_sums(&text, "missing"), None);
    }

    #[test]
    fn hashing_matches_known_vector() {
        let mut h = Sha256::new();
        h.update(b"abc");
        assert_eq!(hex(&h.finalize()), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn ffmpeg_version_line() {
        assert_eq!(parse_ffmpeg_version("ffmpeg version 7.1.1 Copyright (c) 2000-2025").as_deref(), Some("7.1.1"));
        assert_eq!(parse_ffmpeg_version("ffmpeg version n7.0-12-gabc Copyright").as_deref(), Some("n7.0-12-gabc"));
        assert_eq!(parse_ffmpeg_version("something else"), None);
    }

    #[cfg(unix)]
    fn fake_tool(dir: &Path, name: &str, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[cfg(unix)]
    #[test]
    fn lookup_order_configured_tools_dir_path() {
        let tools = tempfile::tempdir().unwrap();
        let on_path = tempfile::tempdir().unwrap();
        let configured = tempfile::tempdir().unwrap();
        let path_var = std::env::join_paths([on_path.path()]).unwrap();

        assert_eq!(find_tool(Tool::YtDlp, None, tools.path(), Some(&path_var)), None);

        let p = fake_tool(on_path.path(), "yt-dlp", "echo path");
        assert_eq!(find_tool(Tool::YtDlp, None, tools.path(), Some(&path_var)), Some(p));

        let t = fake_tool(tools.path(), "yt-dlp", "echo tools");
        assert_eq!(find_tool(Tool::YtDlp, None, tools.path(), Some(&path_var)), Some(t.clone()));

        let c = fake_tool(configured.path(), "yt-dlp_macos", "echo configured");
        assert_eq!(find_tool(Tool::YtDlp, Some(&c), tools.path(), Some(&path_var)), Some(c.clone()));
        // A directory is searched too.
        assert_eq!(find_tool(Tool::YtDlp, Some(configured.path()), tools.path(), Some(&path_var)), Some(c));
        // A missing configured path falls back to auto-detection.
        let missing = configured.path().join("nope");
        assert_eq!(find_tool(Tool::YtDlp, Some(&missing), tools.path(), Some(&path_var)), Some(t));

        // Non-executable files on PATH are ignored.
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join("ffmpeg"), "not executable").unwrap();
        let pv = std::env::join_paths([other.path()]).unwrap();
        assert_eq!(find_tool(Tool::Ffmpeg, None, tools.path(), Some(&pv)), None);
    }

    #[test]
    fn whisper_model_lookup() {
        let tools = tempfile::tempdir().unwrap();
        assert_eq!(find_whisper_model(None, tools.path()), None);
        std::fs::create_dir_all(tools.path().join("models")).unwrap();
        std::fs::write(tools.path().join("models/ggml-small.bin"), b"x").unwrap();
        std::fs::write(tools.path().join("models/ggml-base.en.bin"), b"x").unwrap();
        std::fs::write(tools.path().join("models/other.bin"), b"x").unwrap();
        assert_eq!(find_whisper_model(None, tools.path()), Some(tools.path().join("models/ggml-base.en.bin")));
        let custom = tools.path().join("custom.bin");
        std::fs::write(&custom, b"x").unwrap();
        assert_eq!(find_whisper_model(Some(&custom), tools.path()), Some(custom));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn versions_from_fake_tools() {
        let dir = tempfile::tempdir().unwrap();
        let y = fake_tool(dir.path(), "yt-dlp", "echo 2026.12.12");
        assert_eq!(tool_version(Tool::YtDlp, &y).await.as_deref(), Some("2026.12.12"));
        let f = fake_tool(dir.path(), "ffmpeg", "echo 'ffmpeg version 7.1.1 Copyright (c) 2000-2025 the FFmpeg developers'");
        assert_eq!(tool_version(Tool::Ffmpeg, &f).await.as_deref(), Some("7.1.1"));
        let bad = fake_tool(dir.path(), "broken", "exit 3");
        assert_eq!(tool_version(Tool::YtDlp, &bad).await, None);
    }
}
