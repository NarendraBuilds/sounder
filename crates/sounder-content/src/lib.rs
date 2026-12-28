//! Explore / content sources (PRD §6.7, §7).
//!
//! * **Source registry** (`data/sources.yaml`, bundled; optionally refreshed from a remote URL):
//!   every source has an integration mode and a kill-switch (`enabled`).
//! * **Trending feed** (`data/trending.yaml`): curated metadata + links only — no audio is hosted
//!   or bundled (PRD FR-7.4).
//! * **Valorant agents**: valorant-api.com (unofficial; opt-in) with a bundled fallback list.
//!   Note: valorant-api.com's `voiceLine` field is currently `null`, so no voice-line URLs are fetched.
//! * **Freesound** API v2 (user-supplied token) — CC-licensed search and HQ-preview download.
//! * **URL import**: direct audio links, Myinstants pages (parse the `/media/sounds/*.mp3` link),
//!   or yt-dlp for YouTube/TikTok/Instagram/Reddit/X (prefers `bestaudio[ext=m4a]`, or `-x wav` when
//!   ffmpeg is available). Always shows a personal-use rights notice first.
//! * **Helper tools**: locate/install yt-dlp; optional ffmpeg and whisper.cpp (`whisper-cli`).
//!
//! All network I/O is async (tokio) with timeouts and a descriptive User-Agent.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sounder_model::{ExploreFeed, Facet, FreesoundPage, License, SourceInfo, ToolStatus, TrendingItem, UrlInspection, ValorantAgent};

#[derive(Debug, thiserror::Error)]
pub enum ContentError {
    #[error("network error: {0}")]
    Network(String),
    #[error("source disabled: {0}")]
    SourceDisabled(String),
    #[error("unsupported url: {0}")]
    Unsupported(String),
    #[error("tool missing: {0}")]
    ToolMissing(String),
    #[error("tool failed: {0}")]
    ToolFailed(String),
    #[error("api key required")]
    ApiKeyRequired,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("parse error: {0}")]
    Parse(String),
}

pub type Result<T, E = ContentError> = std::result::Result<T, E>;

#[derive(Debug, Clone)]
pub struct ContentConfig {
    /// Cache dir for the remote feed/agents JSON.
    pub cache_dir: PathBuf,
    /// Where Sounder-managed tools (yt-dlp) are installed.
    pub tools_dir: PathBuf,
    /// Optional remote override for the registry + trending feed (same schema as the bundled files).
    pub remote_feed_url: Option<String>,
    pub user_agent: String,
}

/// User-configured tool paths (from `IntegrationSettings`); `None` = auto-detect.
#[derive(Debug, Clone, Default)]
pub struct ToolPaths {
    pub ytdlp: Option<PathBuf>,
    pub ffmpeg: Option<PathBuf>,
    pub whisper_cli: Option<PathBuf>,
    pub whisper_model: Option<PathBuf>,
}

/// A downloaded file ready for `Library::import_file`. The caller deletes `path` afterwards.
#[derive(Debug, Clone)]
pub struct DownloadedAudio {
    pub path: PathBuf,
    pub title: Option<String>,
    pub source_id: String,
    pub source_url: String,
    pub license: License,
    pub attribution: Option<String>,
    pub suggested_tags: BTreeMap<Facet, Vec<String>>,
}

/// Progress callback for downloads: (fraction 0..1 if known, message).
pub type ProgressFn = Box<dyn Fn(Option<f32>, &str) + Send + Sync>;

pub struct ContentService {
    config: ContentConfig,
}

impl ContentService {
    pub fn new(config: ContentConfig) -> Result<Self> {
        std::fs::create_dir_all(&config.cache_dir)?;
        std::fs::create_dir_all(&config.tools_dir)?;
        Ok(Self { config })
    }

    pub fn config(&self) -> &ContentConfig {
        &self.config
    }

    /// The bundled source registry (`data/sources.yaml`).
    pub fn bundled_sources() -> Vec<SourceInfo> {
        Vec::new()
    }

    /// The bundled trending feed (`data/trending.yaml`).
    pub fn bundled_trending() -> Vec<TrendingItem> {
        Vec::new()
    }

    /// Bundled Valorant agent list (names, roles, ability names; no icons/audio).
    pub fn bundled_agents() -> Vec<ValorantAgent> {
        Vec::new()
    }

    /// Current registry (remote override if fetched, else bundled).
    pub fn sources(&self) -> Vec<SourceInfo> {
        Self::bundled_sources()
    }

    /// Trending + sources. `refresh` refetches the remote feed (falls back to cache, then bundled;
    /// `offline = true` when the remote couldn't be reached).
    pub async fn explore_feed(&self, refresh: bool) -> ExploreFeed {
        let _ = refresh;
        ExploreFeed { updated_at: String::new(), trending: Self::bundled_trending(), sources: self.sources(), offline: true }
    }

    /// Agents from valorant-api.com when `use_api` (cached 24 h), else bundled.
    pub async fn valorant_agents(&self, use_api: bool) -> Vec<ValorantAgent> {
        let _ = use_api;
        Self::bundled_agents()
    }

    /// Freesound text search (API v2 `search/text`), 1-based `page`, 30 per page.
    pub async fn freesound_search(&self, api_key: &str, query: &str, page: u32) -> Result<FreesoundPage> {
        let _ = (api_key, query, page);
        Err(ContentError::ApiKeyRequired)
    }

    /// Download a Freesound sound's HQ MP3 preview into `dest_dir`.
    pub async fn freesound_download(&self, api_key: &str, sound_id: u64, dest_dir: &Path) -> Result<DownloadedAudio> {
        let _ = (api_key, sound_id, dest_dir);
        Err(ContentError::ApiKeyRequired)
    }

    /// Classify a URL (which importer, which source, blocked?) and fetch its title when cheap.
    pub async fn inspect_url(&self, url: &str, tools: &ToolPaths) -> UrlInspection {
        let _ = tools;
        UrlInspection {
            url: url.into(),
            source_id: "unknown".into(),
            title: None,
            method: sounder_model::UrlImportMethod::Unsupported,
            blocked_reason: Some("not implemented".into()),
            rights_notice: String::new(),
            suggested_tags: BTreeMap::new(),
        }
    }

    /// Download the audio behind `url` into `dest_dir`. Max 60 s of audio / 50 MB.
    pub async fn download_url(&self, url: &str, tools: &ToolPaths, dest_dir: &Path, progress: Option<ProgressFn>) -> Result<DownloadedAudio> {
        let _ = (url, tools, dest_dir, progress);
        Err(ContentError::Unsupported(url.into()))
    }

    pub async fn tool_status(&self, tools: &ToolPaths) -> ToolStatus {
        let _ = tools;
        ToolStatus::default()
    }

    /// Download the latest yt-dlp release binary into `tools_dir` (GitHub releases, checksum verified).
    pub async fn install_ytdlp(&self) -> Result<PathBuf> {
        Err(ContentError::ToolMissing("yt-dlp".into()))
    }

    /// Transcribe a 16 kHz mono WAV with whisper.cpp (`whisper-cli -m <model> -f <wav> -nt -otxt`).
    pub async fn transcribe(&self, wav_16k: &Path, tools: &ToolPaths) -> Result<String> {
        let _ = (wav_16k, tools);
        Err(ContentError::ToolMissing("whisper-cli".into()))
    }
}
