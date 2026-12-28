//! URL inspection and import: registry gating (kill-switch, reference-only sources), direct
//! downloads, Myinstants pages, yt-dlp, and the Opus/WebM → WAV conversion with ffmpeg.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sounder_model::{Facet, IntegrationMode, License, SourceInfo, UrlImportMethod, UrlInspection};
use url::Url;

use crate::classify::{UrlClass, classify_url};
use crate::files::{PartGuard, read_head, sanitize_stem, sniff_audio, title_from_file_name, unique_path};
use crate::myinstants::{InstantPage, parse_instant_page};
use crate::process::{RunError, run_capture, tail_lines};
use crate::rights::rights_notice;
use crate::tools::Tool;
use crate::{ContentError, ContentService, DownloadedAudio, MAX_CLIP_SECONDS, MAX_DOWNLOAD_BYTES, ProgressFn, Result, ToolPaths};
use crate::{data, http, tags, ytdlp};

const PAGE_MAX_BYTES: u64 = 2 * 1024 * 1024;
const PAGE_TIMEOUT: Duration = Duration::from_secs(15);
const FFMPEG_TIMEOUT: Duration = Duration::from_secs(120);
const GENERIC_SOURCE: &str = "url";
const YTDLP_MISSING: &str = "yt-dlp is not installed — install it in Settings → Tools";

/// Fallback when even the generic `url` source is missing from the registry.
fn generic_source() -> SourceInfo {
    SourceInfo {
        id: GENERIC_SOURCE.into(),
        name: "Web link".into(),
        url: String::new(),
        description: String::new(),
        mode: IntegrationMode::UrlImport,
        license: License::PersonalUse,
        tos_url: None,
        verified_at: String::new(),
        enabled: true,
        notes: None,
        default_tags: BTreeMap::new(),
    }
}

/// Is the source allowed to import this URL? (kill-switch → URL class → integration mode)
fn gate(class: &UrlClass, source: &SourceInfo) -> Result<()> {
    if !source.enabled {
        return Err(ContentError::SourceDisabled(source.name.clone()));
    }
    if class.method == UrlImportMethod::Unsupported {
        let reason = class.unsupported_reason.clone().unwrap_or_else(|| "This link can't be imported.".into());
        return Err(ContentError::Unsupported(reason));
    }
    if matches!(source.mode, IntegrationMode::Reference | IntegrationMode::Unsupported) {
        return Err(ContentError::Unsupported(format!(
            "{} is listed for reference only; Sounder doesn't import from it.",
            source.name
        )));
    }
    Ok(())
}

/// User-facing reason for a blocked import.
fn blocked_reason(e: &ContentError) -> String {
    match e {
        ContentError::SourceDisabled(name) => format!("{name} is disabled (source kill-switch)"),
        ContentError::Unsupported(m) | ContentError::ToolMissing(m) | ContentError::ToolFailed(m) => m.clone(),
        other => other.to_string(),
    }
}

/// Title from the URL's last path segment (`/sounds/vine-boom.mp3` → "vine boom").
fn title_from_url(url: &Url) -> Option<String> {
    url.path_segments().and_then(|mut s| s.rfind(|p| !p.is_empty())).and_then(title_from_file_name)
}

fn suggest(source: &SourceInfo, title: Option<&str>) -> BTreeMap<Facet, Vec<String>> {
    tags::suggest_tags(&source.default_tags, title, &[], data::bundled_agents())
}

impl ContentService {
    /// Registry entry for `id`, falling back to the generic `url` source.
    fn source_or_generic(&self, id: &str) -> SourceInfo {
        let sources = self.sources();
        sources
            .iter()
            .find(|s| s.id == id)
            .or_else(|| sources.iter().find(|s| s.id == GENERIC_SOURCE))
            .cloned()
            .unwrap_or_else(generic_source)
    }

    /// Classify and resolve the HEAD probe for unknown links.
    async fn resolve_method(&self, class: &UrlClass, url: &Url) -> UrlImportMethod {
        if class.needs_probe {
            if http::probe_is_audio(&self.client, url).await { UrlImportMethod::Direct } else { UrlImportMethod::YtDlp }
        } else {
            class.method
        }
    }

    async fn fetch_instant_page(&self, page_url: &Url) -> Result<InstantPage> {
        let html = http::get_text(&self.client, page_url.as_str(), PAGE_MAX_BYTES, PAGE_TIMEOUT, &[]).await?;
        Ok(parse_instant_page(&html, page_url))
    }

    pub(crate) async fn inspect_url_impl(&self, input: &str, tools: &ToolPaths) -> UrlInspection {
        let class = classify_url(input);
        let source = self.source_or_generic(&class.source_id);
        let mut out = UrlInspection {
            url: class.url.clone(),
            source_id: source.id.clone(),
            title: None,
            method: class.method,
            blocked_reason: None,
            rights_notice: rights_notice(&source),
            suggested_tags: BTreeMap::new(),
        };
        let parsed = Url::parse(&class.url).ok();
        let gated = gate(&class, &source).and_then(|()| parsed.ok_or_else(|| ContentError::Unsupported("invalid URL".into())));
        let url = match gated {
            Ok(u) => u,
            Err(e) => {
                out.blocked_reason = Some(blocked_reason(&e));
                out.suggested_tags = suggest(&source, None);
                return out;
            }
        };

        out.method = self.resolve_method(&class, &url).await;
        match out.method {
            UrlImportMethod::Direct => out.title = title_from_url(&url),
            UrlImportMethod::Myinstants => match self.fetch_instant_page(&url).await {
                Ok(page) => {
                    out.title = page.title;
                    if page.sound_url.is_none() {
                        out.blocked_reason = Some("Couldn't find the sound file on this Myinstants page.".into());
                    }
                }
                Err(e) => out.blocked_reason = Some(format!("Couldn't load the Myinstants page: {}", blocked_reason(&e))),
            },
            UrlImportMethod::Freesound => {}
            UrlImportMethod::YtDlp => match self.locate(Tool::YtDlp, tools.ytdlp.as_deref()) {
                None => out.blocked_reason = Some(YTDLP_MISSING.into()),
                Some(bin) => match ytdlp::inspect(&bin, url.as_str()).await {
                    Ok(info) => {
                        out.title = info.title;
                        if info.is_live {
                            out.blocked_reason = Some("Live streams can't be imported.".into());
                        } else if let Some(d) = info.duration_s.filter(|d| *d > f64::from(MAX_CLIP_SECONDS)) {
                            out.blocked_reason = Some(format!(
                                "This clip is {} s long; Sounder imports clips of up to {MAX_CLIP_SECONDS} s. Use a shorter clip.",
                                d.round() as u64
                            ));
                        }
                    }
                    Err(ContentError::Unsupported(m)) => {
                        if class.needs_probe {
                            out.method = UrlImportMethod::Unsupported;
                            out.blocked_reason =
                                Some("This link isn't an audio file and yt-dlp found no video or audio on the page.".into());
                        } else {
                            out.blocked_reason = Some(m);
                        }
                    }
                    // Timeouts and transient failures: don't block; the download reports the real error.
                    Err(e) => tracing::warn!("yt-dlp inspect of {url} failed: {e}"),
                },
            },
            UrlImportMethod::Unsupported => {
                out.blocked_reason = Some(class.unsupported_reason.clone().unwrap_or_else(|| "This link can't be imported.".into()));
            }
        }
        out.suggested_tags = suggest(&source, out.title.as_deref());
        out
    }

    pub(crate) async fn download_url_impl(
        &self,
        input: &str,
        tools: &ToolPaths,
        dest_dir: &Path,
        progress: Option<&ProgressFn>,
    ) -> Result<DownloadedAudio> {
        let class = classify_url(input);
        let source = self.source_or_generic(&class.source_id);
        gate(&class, &source)?;
        let url = Url::parse(&class.url).map_err(|e| ContentError::Unsupported(format!("invalid URL: {e}")))?;

        let (path, title) = match self.resolve_method(&class, &url).await {
            UrlImportMethod::Freesound => return Err(ContentError::ApiKeyRequired),
            UrlImportMethod::Unsupported => {
                return Err(ContentError::Unsupported(
                    class.unsupported_reason.clone().unwrap_or_else(|| "This link can't be imported.".into()),
                ));
            }
            UrlImportMethod::Direct => {
                let title = title_from_url(&url);
                let stem = sanitize_stem(title.as_deref().unwrap_or("clip"));
                let path = http::download_audio(&self.client, &url, dest_dir, &stem, MAX_DOWNLOAD_BYTES, progress).await?;
                (path, title)
            }
            UrlImportMethod::Myinstants => {
                if let Some(p) = progress {
                    p(None, "Reading the Myinstants page…");
                }
                let page = self.fetch_instant_page(&url).await?;
                let sound = page
                    .sound_url
                    .ok_or_else(|| ContentError::Parse("couldn't find the sound file on this Myinstants page".into()))?;
                let title = page.title.or_else(|| title_from_url(&sound));
                let stem = sanitize_stem(title.as_deref().unwrap_or("myinstants"));
                let path = http::download_audio(&self.client, &sound, dest_dir, &stem, MAX_DOWNLOAD_BYTES, progress).await?;
                (path, title)
            }
            UrlImportMethod::YtDlp => {
                let bin = self.locate(Tool::YtDlp, tools.ytdlp.as_deref()).ok_or_else(|| ContentError::ToolMissing(YTDLP_MISSING.into()))?;
                let ffmpeg = self.locate(Tool::Ffmpeg, tools.ffmpeg.as_deref());
                let (path, title) = ytdlp::download(&bin, ffmpeg.as_deref(), url.as_str(), dest_dir, progress).await?;
                (path, title.or_else(|| title_from_url(&url)))
            }
        };

        let path = self.ensure_decodable(path, tools, progress).await?;
        let suggested_tags = suggest(&source, title.as_deref());
        Ok(DownloadedAudio {
            path,
            title,
            source_id: source.id.clone(),
            source_url: class.url.clone(),
            license: source.license,
            attribution: None,
            suggested_tags,
        })
    }

    /// Opus and WebM/Matroska audio can't be decoded by the library: convert them to WAV with
    /// ffmpeg (the original is deleted). Without ffmpeg the download is deleted and
    /// [`ContentError::ToolMissing`] is returned. Other formats are returned unchanged.
    async fn ensure_decodable(&self, path: PathBuf, tools: &ToolPaths, progress: Option<&ProgressFn>) -> Result<PathBuf> {
        let head = read_head(&path, 64).await?;
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let needs_conversion = match sniff_audio(&head) {
            Some(kind) => matches!(kind, "opus" | "webm"),
            None => matches!(ext.as_str(), "opus" | "webm" | "weba"),
        };
        if !needs_conversion {
            return Ok(path);
        }
        let _original = PartGuard::new(path.clone());
        let ffmpeg = self.locate(Tool::Ffmpeg, tools.ffmpeg.as_deref()).ok_or_else(|| {
            ContentError::ToolMissing("ffmpeg is needed to convert this Opus/WebM audio — set its path in Settings → Tools".into())
        })?;
        if let Some(p) = progress {
            p(None, "Converting to WAV…");
        }
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let stem = path.file_stem().and_then(|s| s.to_str()).map(sanitize_stem).unwrap_or_else(|| "clip".into());
        let wav = unique_path(&dir, &stem, "wav");
        let mut wav_guard = PartGuard::new(wav.clone());
        let args: Vec<std::ffi::OsString> = vec![
            "-nostdin".into(),
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-y".into(),
            "-i".into(),
            path.clone().into_os_string(),
            "-vn".into(),
            wav.clone().into_os_string(),
        ];
        let out = run_capture(&ffmpeg, &args, FFMPEG_TIMEOUT).await.map_err(|e| match e {
            RunError::Spawn(e) => ContentError::ToolFailed(format!("ffmpeg couldn't start: {e}")),
            RunError::Timeout => ContentError::ToolFailed("ffmpeg timed out converting the audio".into()),
        })?;
        if !out.status.success() || !wav.is_file() {
            return Err(ContentError::ToolFailed(format!("ffmpeg couldn't convert the audio: {}", tail_lines(&out.stderr, 2))));
        }
        wav_guard.disarm();
        // `_original` deletes the Opus/WebM file on drop.
        Ok(wav)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(enabled: bool, mode: IntegrationMode) -> SourceInfo {
        SourceInfo { enabled, mode, name: "Example".into(), ..generic_source() }
    }

    #[test]
    fn gating_order() {
        let ok = classify_url("https://www.youtube.com/watch?v=abc");
        assert!(gate(&ok, &source(true, IntegrationMode::UrlImport)).is_ok());
        assert!(gate(&ok, &source(true, IntegrationMode::Api)).is_ok());
        assert!(matches!(gate(&ok, &source(false, IntegrationMode::UrlImport)), Err(ContentError::SourceDisabled(n)) if n == "Example"));
        assert!(matches!(gate(&ok, &source(true, IntegrationMode::Reference)), Err(ContentError::Unsupported(_))));
        let search = classify_url("https://www.youtube.com/results?search_query=vine+boom");
        match gate(&search, &source(true, IntegrationMode::UrlImport)) {
            Err(ContentError::Unsupported(m)) => assert!(m.contains("single video")),
            other => panic!("{other:?}"),
        }
        assert_eq!(blocked_reason(&ContentError::SourceDisabled("TikTok".into())), "TikTok is disabled (source kill-switch)");
    }

    #[test]
    fn titles_from_urls() {
        let u = Url::parse("https://example.com/sounds/sad_violin.mp3?x=1").unwrap();
        assert_eq!(title_from_url(&u).as_deref(), Some("sad violin"));
        let u = Url::parse("https://example.com/").unwrap();
        assert_eq!(title_from_url(&u), None);
    }
}
