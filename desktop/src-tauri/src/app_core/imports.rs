//! Imports (local files, URLs, Freesound), transcription and the Explore wrappers.

use std::path::{Path, PathBuf};

use sounder_content::{DownloadedAudio, ProgressFn, ToolPaths};
use sounder_model::{
    Clip, ClipPatch, ExploreFeed, FreesoundHit, FreesoundPage, ImportOptions, ImportProgress, ImportResult, ImportStage,
    IntegrationSettings, License, ToolStatus, UrlImportMethod, UrlInspection, ValorantAgent,
};

use super::{AppCore, CoreError, CoreResult};
use crate::events::{EV_IMPORT_PROGRESS, EV_LIBRARY_CHANGED, LibraryChanged, UiSink, emit};

/// Sample rate whisper.cpp expects.
const WHISPER_RATE: u32 = 16_000;
/// Longest audio sent to transcription.
const TRANSCRIBE_MAX_MS: u32 = 60_000;
/// Shown when a Freesound link is imported without an API key (matches the mock backend).
pub(super) const FREESOUND_KEY_NEEDED: &str = "Add a Freesound API key in Settings → Integrations to import from Freesound.";

fn non_blank(value: &Option<String>) -> Option<String> {
    value.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(str::to_string)
}

/// External tool paths from the integration settings (blank = auto-detect).
pub fn tool_paths(integrations: &IntegrationSettings) -> ToolPaths {
    ToolPaths {
        ytdlp: non_blank(&integrations.ytdlp_path).map(PathBuf::from),
        ffmpeg: non_blank(&integrations.ffmpeg_path).map(PathBuf::from),
        whisper_cli: non_blank(&integrations.whisper_cli_path).map(PathBuf::from),
        whisper_model: non_blank(&integrations.whisper_model_path).map(PathBuf::from),
    }
}

/// Import options for a downloaded file: what the user chose wins, the download fills the
/// provenance (source, URL, license, attribution), the title and suggested tags.
pub fn merge_download_options(mut opts: ImportOptions, download: &DownloadedAudio) -> ImportOptions {
    if (opts.source_id.trim().is_empty() || opts.source_id == "local") && !download.source_id.is_empty() {
        opts.source_id = download.source_id.clone();
    }
    if non_blank(&opts.source_url).is_none() {
        opts.source_url = Some(download.source_url.trim().to_string()).filter(|u| !u.is_empty());
    }
    if download.license != License::Unknown {
        opts.license = download.license;
    }
    if non_blank(&opts.attribution).is_none() {
        opts.attribution = non_blank(&download.attribution);
    }
    if non_blank(&opts.name).is_none() {
        opts.name = non_blank(&download.title);
    }
    for (facet, values) in &download.suggested_tags {
        let entry = opts.tags.entry(*facet).or_default();
        for v in values {
            if !entry.iter().any(|e| e.eq_ignore_ascii_case(v)) {
                entry.push(v.clone());
            }
        }
    }
    opts
}

/// Import options for a Freesound hit (its license and attribution always apply: CC terms).
pub fn apply_freesound_hit(mut opts: ImportOptions, hit: &FreesoundHit) -> ImportOptions {
    opts.source_id = "freesound".into();
    opts.source_url = Some(hit.page_url.clone()).filter(|u| !u.is_empty()).or(opts.source_url);
    opts.license = hit.license;
    if !hit.attribution.trim().is_empty() {
        opts.attribution = Some(hit.attribution.clone());
    }
    if non_blank(&opts.name).is_none() && !hit.name.trim().is_empty() {
        opts.name = Some(hit.name.trim().to_string());
    }
    opts
}

fn progress(sink: &dyn UiSink, input: &str, stage: ImportStage, fraction: Option<f32>, message: Option<String>) {
    emit(sink, EV_IMPORT_PROGRESS, &ImportProgress { input: input.to_string(), stage, fraction, message });
}

fn failed(input: &str, error: impl Into<String>) -> ImportResult {
    ImportResult { input: input.to_string(), clip: None, error: Some(error.into()), warnings: Vec::new() }
}

/// A fresh scratch directory under the data dir (removed by [`ScratchDir`]'s drop).
pub(super) struct ScratchDir(pub(super) PathBuf);

impl ScratchDir {
    pub(super) fn new(data_dir: &Path) -> std::io::Result<Self> {
        let dir = data_dir.join("tmp").join(uuid::Uuid::new_v4().simple().to_string());
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::debug!("could not remove {}: {e}", self.0.display());
        }
    }
}

impl AppCore {
    fn tools(&self) -> ToolPaths {
        tool_paths(&self.settings.read().integrations)
    }

    fn emit_progress(&self, input: &str, stage: ImportStage, fraction: Option<f32>, message: Option<String>) {
        progress(&*self.sink, input, stage, fraction, message);
    }

    fn finish_import(&self, result: &ImportResult) {
        match &result.error {
            Some(e) => self.emit_progress(&result.input, ImportStage::Failed, None, Some(e.clone())),
            None => self.emit_progress(&result.input, ImportStage::Done, Some(1.0), None),
        }
    }

    /// Import local files one by one (progress per file).
    pub async fn import_files(&self, paths: Vec<String>, options: ImportOptions) -> CoreResult<Vec<ImportResult>> {
        let mut results = Vec::with_capacity(paths.len());
        for path in paths {
            if self.is_shutting_down() {
                break;
            }
            self.emit_progress(&path, ImportStage::Decoding, None, None);
            let opts = options.clone();
            let input = path.clone();
            let result = self
                .run_blocking(move |core| core.library.import_file(Path::new(&input), &opts))
                .await
                .unwrap_or_else(|e| failed(&path, e.to_string()));
            self.finish_import(&result);
            results.push(result);
        }
        Ok(results)
    }

    /// Import a file the content service downloaded into `scratch`.
    async fn import_download(&self, input: &str, download: DownloadedAudio, options: ImportOptions) -> ImportResult {
        self.emit_progress(input, ImportStage::Analyzing, None, None);
        let opts = merge_download_options(options, &download);
        let path = download.path.clone();
        let mut result = self
            .run_blocking(move |core| core.library.import_file(&path, &opts))
            .await
            .unwrap_or_else(|e| failed(input, e.to_string()));
        result.input = input.to_string();
        if result.error.is_none()
            && let Some(clip) = result.clip.clone()
            && self.whisper_configured()
        {
            self.emit_progress(input, ImportStage::Transcribing, None, None);
            match self.transcribe_clip(&clip.id).await {
                Ok(updated) => result.clip = Some(updated),
                Err(e) => result.warnings.push(format!("Transcription failed: {e}")),
            }
        }
        result
    }

    fn whisper_configured(&self) -> bool {
        let tools = self.tools();
        tools.whisper_cli.is_some() && tools.whisper_model.is_some()
    }

    /// Download a URL (yt-dlp, direct or a Freesound sound through the API) and import it.
    /// Download failures (including a missing Freesound key) are returned in the result, not as
    /// an error.
    pub async fn import_url(&self, url: String, options: ImportOptions) -> CoreResult<ImportResult> {
        let content = self.content()?;
        let url = url.trim().to_string();
        if url.is_empty() {
            return Err(CoreError::Invalid("Enter a link to import.".into()));
        }
        self.emit_progress(&url, ImportStage::Resolving, None, None);
        let scratch = ScratchDir::new(&self.data_dir).map_err(|e| CoreError::Failed(format!("Could not create a temp folder: {e}")))?;
        let sink = self.sink.clone();
        let input = url.clone();
        let on_progress: ProgressFn = Box::new(move |fraction, message| {
            progress(&*sink, &input, ImportStage::Downloading, fraction, Some(message.to_string()));
        });
        self.emit_progress(&url, ImportStage::Downloading, None, None);
        let tools = self.tools();
        // Freesound pages need the API (the page itself has no downloadable audio).
        let downloaded = match (sounder_content::freesound_sound_id(&url), self.freesound_key()) {
            (Some(_), Err(_)) => Err(FREESOUND_KEY_NEEDED.to_string()),
            (Some(id), Ok(key)) => content.freesound_download(&key, id, &scratch.0).await.map_err(|e| format!("Download failed: {e}")),
            (None, _) => content
                .download_url(&url, &tools, &scratch.0, Some(on_progress))
                .await
                .map_err(|e| format!("Download failed: {e}")),
        };
        let result = match downloaded {
            Ok(download) => self.import_download(&url, download, options).await,
            Err(message) => failed(&url, message),
        };
        self.finish_import(&result);
        drop(scratch);
        Ok(result)
    }

    /// Download a Freesound hit and import it with its license and attribution.
    pub async fn import_freesound(&self, hit: FreesoundHit, options: ImportOptions) -> CoreResult<ImportResult> {
        let key = self.freesound_key()?;
        let content = self.content()?;
        let input = if hit.page_url.is_empty() { format!("freesound:{}", hit.id) } else { hit.page_url.clone() };
        self.emit_progress(&input, ImportStage::Downloading, None, None);
        let scratch = ScratchDir::new(&self.data_dir).map_err(|e| CoreError::Failed(format!("Could not create a temp folder: {e}")))?;
        let options = apply_freesound_hit(options, &hit);
        let result = match content.freesound_download(&key, hit.id, &scratch.0).await {
            Ok(download) => self.import_download(&input, download, options).await,
            Err(e) => failed(&input, format!("Download failed: {e}")),
        };
        self.finish_import(&result);
        drop(scratch);
        Ok(result)
    }

    fn freesound_key(&self) -> CoreResult<String> {
        non_blank(&self.settings.read().integrations.freesound_api_key)
            .ok_or_else(|| CoreError::Invalid("Freesound API key required. Add it in Settings → Integrations.".into()))
    }

    /// Transcribe a clip with whisper.cpp and store the transcript.
    pub async fn transcribe_clip(&self, clip_id: &str) -> CoreResult<Clip> {
        let content = self.content()?;
        let tools = self.tools();
        let scratch = ScratchDir::new(&self.data_dir).map_err(|e| CoreError::Failed(format!("Could not create a temp folder: {e}")))?;
        let wav_path = scratch.0.join("clip.wav");
        let id = clip_id.to_string();
        let target = wav_path.clone();
        self.run_blocking(move |core| -> CoreResult<()> {
            let wav = core.library.render_wav(&id, WHISPER_RATE, Some(TRANSCRIBE_MAX_MS))?;
            std::fs::write(&target, wav).map_err(|e| CoreError::Failed(format!("Could not write audio: {e}")))
        })
        .await??;
        let text = content
            .transcribe(&wav_path, &tools)
            .await
            .map_err(|e| CoreError::Failed(format!("Transcription failed: {e}")))?;
        drop(scratch);
        let id = clip_id.to_string();
        let patch = ClipPatch { transcript: Some(text.trim().to_string()), ..Default::default() };
        Ok(self.run_blocking(move |core| core.library.update_clip(&id, &patch)).await??)
    }

    /// Explore feed (bundled + remote).
    pub async fn explore_feed(&self, refresh: bool) -> CoreResult<ExploreFeed> {
        Ok(self.content()?.explore_feed(refresh).await)
    }

    /// Valorant agents (bundled, or from valorant-api.com when enabled); refreshes the
    /// taxonomy's agent values.
    pub async fn valorant_agents(&self) -> CoreResult<Vec<ValorantAgent>> {
        let use_api = self.settings.read().integrations.valorant_api_enabled;
        let agents = self.content()?.valorant_agents(use_api).await;
        self.store_agents(&agents);
        Ok(agents)
    }

    /// Remember agents for the taxonomy; true when the list changed.
    fn store_agents(&self, agents: &[ValorantAgent]) -> bool {
        let list: Vec<(String, String, String)> =
            agents.iter().map(|a| (a.id.clone(), a.name.clone(), a.role.clone())).collect();
        let mut current = self.agents.write();
        if current.as_ref() == Some(&list) {
            return false;
        }
        *current = if list.is_empty() { None } else { Some(list) };
        true
    }

    /// Refresh the agent list in the background (after settings change / at startup).
    pub fn spawn_agent_refresh(&self) {
        let Some(me) = self.arc() else { return };
        let Ok(content) = self.content() else { return };
        self.rt.spawn(async move {
            let use_api = me.settings.read().integrations.valorant_api_enabled;
            let agents = content.valorant_agents(use_api).await;
            if me.store_agents(&agents) {
                emit(&*me.sink, EV_LIBRARY_CHANGED, &LibraryChanged { version: me.library.version() });
                let core = me.clone();
                let _ = tokio::task::spawn_blocking(move || core.broadcast_snapshot()).await;
            }
        });
    }

    /// Facet definitions, with the known agents.
    pub fn taxonomy(&self) -> Vec<sounder_model::FacetDef> {
        match self.agents.read().as_deref() {
            Some(agents) => sounder_model::taxonomy_with_agents(Some(agents)),
            None => sounder_model::taxonomy(),
        }
    }

    /// Search Freesound (needs the API key).
    pub async fn freesound_search(&self, query: &str, page: u32) -> CoreResult<FreesoundPage> {
        let key = self.freesound_key()?;
        self.content()?
            .freesound_search(&key, query, page.max(1))
            .await
            .map_err(|e| CoreError::Failed(format!("Freesound search failed: {e}")))
    }

    /// What importing `url` would do. Freesound links are blocked until an API key is set.
    pub async fn inspect_url(&self, url: &str) -> CoreResult<UrlInspection> {
        let tools = self.tools();
        let mut inspection = self.content()?.inspect_url(url.trim(), &tools).await;
        if inspection.method == UrlImportMethod::Freesound && inspection.blocked_reason.is_none() && self.freesound_key().is_err() {
            inspection.blocked_reason = Some(FREESOUND_KEY_NEEDED.into());
        }
        Ok(inspection)
    }

    /// Which external tools were found.
    pub async fn tool_status(&self) -> CoreResult<ToolStatus> {
        let tools = self.tools();
        Ok(self.content()?.tool_status(&tools).await)
    }

    /// Download yt-dlp into the tools folder; returns the new tool status.
    pub async fn install_ytdlp(&self) -> CoreResult<ToolStatus> {
        let content = self.content()?;
        let path = content.install_ytdlp().await.map_err(|e| CoreError::Failed(format!("Could not install yt-dlp: {e}")))?;
        tracing::info!("yt-dlp installed at {}", path.display());
        self.tool_status().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sounder_model::Facet;
    use std::collections::BTreeMap;

    fn download() -> DownloadedAudio {
        let mut tags = BTreeMap::new();
        tags.insert(Facet::Mood, vec!["funny".to_string(), "Hype".to_string()]);
        DownloadedAudio {
            path: PathBuf::from("/tmp/a.opus"),
            title: Some("  Bruh Sound  ".into()),
            source_id: "youtube".into(),
            source_url: "https://youtu.be/x".into(),
            license: License::Unknown,
            attribution: Some("Uploader".into()),
            suggested_tags: tags,
        }
    }

    #[test]
    fn download_fills_provenance_and_keeps_user_choices() {
        let mut opts = ImportOptions::default();
        opts.tags.insert(Facet::Mood, vec!["hype".to_string()]);
        let out = merge_download_options(opts, &download());
        assert_eq!(out.source_id, "youtube");
        assert_eq!(out.source_url.as_deref(), Some("https://youtu.be/x"));
        assert_eq!(out.license, License::PersonalUse, "unknown license keeps the personal-use default");
        assert_eq!(out.attribution.as_deref(), Some("Uploader"));
        assert_eq!(out.name.as_deref(), Some("Bruh Sound"));
        assert_eq!(out.tags[&Facet::Mood], vec!["hype".to_string(), "funny".to_string()]);

        let opts = ImportOptions {
            name: Some("Mine".into()),
            source_id: "custom".into(),
            source_url: Some("https://example.com".into()),
            attribution: Some("Me".into()),
            ..Default::default()
        };
        let mut d = download();
        d.license = License::CcBy;
        let out = merge_download_options(opts, &d);
        assert_eq!(out.name.as_deref(), Some("Mine"));
        assert_eq!(out.source_id, "custom");
        assert_eq!(out.source_url.as_deref(), Some("https://example.com"));
        assert_eq!(out.attribution.as_deref(), Some("Me"));
        assert_eq!(out.license, License::CcBy);
    }

    #[test]
    fn freesound_hit_sets_license_and_attribution() {
        let hit = FreesoundHit {
            id: 42,
            name: "Door slam".into(),
            username: "bob".into(),
            duration_s: 1.0,
            license: License::CcBy,
            license_url: "https://creativecommons.org/licenses/by/4.0/".into(),
            preview_url: "https://cdn/x.mp3".into(),
            page_url: "https://freesound.org/s/42/".into(),
            tags: vec!["door".into()],
            attribution: "Door slam by bob (CC BY 4.0)".into(),
        };
        let out = apply_freesound_hit(ImportOptions { attribution: Some("ignored".into()), ..Default::default() }, &hit);
        assert_eq!(out.source_id, "freesound");
        assert_eq!(out.source_url.as_deref(), Some("https://freesound.org/s/42/"));
        assert_eq!(out.license, License::CcBy);
        assert_eq!(out.attribution.as_deref(), Some("Door slam by bob (CC BY 4.0)"));
        assert_eq!(out.name.as_deref(), Some("Door slam"));
    }

    #[test]
    fn tool_paths_ignore_blank_values() {
        let integrations = IntegrationSettings {
            ytdlp_path: Some("  ".into()),
            ffmpeg_path: Some("C:\\ffmpeg\\ffmpeg.exe".into()),
            ..Default::default()
        };
        let tools = tool_paths(&integrations);
        assert_eq!(tools.ytdlp, None);
        assert_eq!(tools.ffmpeg, Some(PathBuf::from("C:\\ffmpeg\\ffmpeg.exe")));
        assert_eq!(tools.whisper_cli, None);
    }

    #[test]
    fn scratch_dir_is_removed_on_drop() {
        let root = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let dir = ScratchDir::new(root.path()).unwrap_or_else(|e| panic!("{e}"));
        let path = dir.0.clone();
        std::fs::write(path.join("x"), b"1").unwrap_or_else(|e| panic!("{e}"));
        drop(dir);
        assert!(!path.exists());
    }
}
