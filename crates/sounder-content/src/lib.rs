//! Explore / content sources (PRD §6.7, §7).
//!
//! * **Source registry** (`data/sources.yaml`, bundled; optionally refreshed from a remote URL):
//!   every source has an integration mode and a kill-switch (`enabled`). Disabled sources are still
//!   reported by [`ContentService::sources`] (with `enabled: false`) but their importers refuse to run
//!   and their trending entries are hidden.
//! * **Trending feed** (`data/trending.yaml`): curated metadata + links only — no audio is hosted
//!   or bundled (PRD FR-7.4). Links are deterministic *search* URLs, never guessed item slugs.
//! * **Valorant agents**: valorant-api.com (unofficial; opt-in) with a bundled fallback list
//!   (`data/agents.json`, built from the API on 2026-12-28 with icons stripped).
//!   valorant-api.com's `voiceLine` field is `null` for every agent, so no audio comes from it.
//! * **Valorant voice lines** ([`wiki`]): each agent's `<Agent>/Quotes` page on the Valorant Wiki
//!   (Fandom), read through the MediaWiki parse API. Lines are listed with their section, transcript
//!   and line type; audio is only fetched from `static.wikia.nocookie.net/valorant/` URLs found on
//!   that page, by line id.
//! * **Freesound** API v2 (user-supplied token) — CC-licensed search and HQ-preview download.
//!   The API reports licenses by name ("Attribution", "Attribution NonCommercial",
//!   "Creative Commons 0"); legacy license URLs are mapped too.
//! * **URL import**: direct audio links, Myinstants pages (parse the `/media/sounds/*.mp3` link),
//!   or yt-dlp for YouTube/TikTok/Instagram/Reddit/X (prefers `bestaudio[ext=m4a]`, or `-x wav` when
//!   ffmpeg is available). Always shows a personal-use rights notice first (PRD FR-7.3).
//! * **Helper tools**: locate/install yt-dlp (checksum-verified GitHub release); optional ffmpeg and
//!   whisper.cpp (`whisper-cli`).
//!
//! All network I/O is async (tokio) with timeouts and a descriptive User-Agent. TLS uses rustls with
//! the *ring* provider (no aws-lc), matching the rest of the workspace.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use sounder_model::{
    AgentVoiceLines, ExploreFeed, Facet, FreesoundPage, License, SourceInfo, ToolStatus, TrendingItem, UrlInspection,
    ValorantAgent, VoiceLine,
};

mod agents;
pub mod classify;
mod data;
mod feed;
mod files;
pub mod freesound;
mod html;
mod http;
mod import;
pub mod myinstants;
mod process;
mod rights;
pub mod tags;
mod tools;
mod whisper;
pub mod wiki;
pub mod ytdlp;

#[cfg(test)]
mod tests;

pub use classify::{UrlClass, classify_url, parse_web_url};
pub use data::{FeedDocument, parse_feed_document};
pub use freesound::freesound_sound_id;
pub use wiki::{voice_line_key, voice_line_misleading, voice_line_tags};

/// Largest file any importer downloads (PRD: max 50 MB per clip).
pub const MAX_DOWNLOAD_BYTES: u64 = 50 * 1024 * 1024;
/// Longest clip yt-dlp is allowed to fetch, in seconds.
pub const MAX_CLIP_SECONDS: u32 = 60;

/// Errors returned by [`ContentService`].
#[derive(Debug, thiserror::Error)]
pub enum ContentError {
    /// HTTP/transport failure or an unexpected HTTP status.
    #[error("network error: {0}")]
    Network(String),
    /// The source is switched off in the registry (kill-switch). Carries the source's display name.
    #[error("source disabled: {0}")]
    SourceDisabled(String),
    /// The URL can't be imported (search page, reference-only site, not audio, too long …).
    #[error("unsupported url: {0}")]
    Unsupported(String),
    /// A helper tool (yt-dlp, ffmpeg, whisper-cli, whisper model) wasn't found.
    #[error("tool missing: {0}")]
    ToolMissing(String),
    /// A helper tool ran but failed (non-zero exit, timeout, checksum mismatch …).
    #[error("tool failed: {0}")]
    ToolFailed(String),
    /// The operation needs a Freesound API key (missing or rejected).
    #[error("api key required")]
    ApiKeyRequired,
    /// Local file-system error.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// Malformed remote data (feed, API JSON, HTML without the expected link).
    #[error("parse error: {0}")]
    Parse(String),
}

/// Result alias for this crate.
pub type Result<T, E = ContentError> = std::result::Result<T, E>;

/// Static configuration of the content service.
#[derive(Debug, Clone)]
pub struct ContentConfig {
    /// Cache dir for the remote feed/agents JSON.
    pub cache_dir: PathBuf,
    /// Where Sounder-managed tools (yt-dlp) are installed.
    pub tools_dir: PathBuf,
    /// Optional remote override for the registry + trending feed (same schema as the bundled files,
    /// JSON or YAML; see [`FeedDocument`]).
    pub remote_feed_url: Option<String>,
    /// User-Agent for every HTTP request (empty = `Sounder/<version>`).
    pub user_agent: String,
}

/// User-configured tool paths (from `IntegrationSettings`); `None` = auto-detect.
///
/// Detection order for every tool: configured path → `tools_dir` → `PATH`.
#[derive(Debug, Clone, Default)]
pub struct ToolPaths {
    /// yt-dlp executable.
    pub ytdlp: Option<PathBuf>,
    /// ffmpeg executable (or the directory containing it).
    pub ffmpeg: Option<PathBuf>,
    /// whisper.cpp CLI (`whisper-cli`).
    pub whisper_cli: Option<PathBuf>,
    /// whisper.cpp ggml model; default = first `ggml-*.bin` in `tools_dir/models` or `tools_dir`.
    pub whisper_model: Option<PathBuf>,
}

/// A downloaded file ready for `Library::import_file`. The caller deletes `path` afterwards.
#[derive(Debug, Clone)]
pub struct DownloadedAudio {
    /// Downloaded (or converted) audio file inside the requested `dest_dir`.
    pub path: PathBuf,
    /// Title from the source page / API, when known.
    pub title: Option<String>,
    /// Registry id of the source (see `sources.yaml`).
    pub source_id: String,
    /// The page/URL the clip was imported from.
    pub source_url: String,
    /// License to store in the clip's provenance.
    pub license: License,
    /// Attribution string (Freesound: always set).
    pub attribution: Option<String>,
    /// Source default tags merged with title-keyword suggestions (stored facets only).
    pub suggested_tags: BTreeMap<Facet, Vec<String>>,
}

/// Progress callback for downloads: (fraction 0..1 if known, message).
pub type ProgressFn = Box<dyn Fn(Option<f32>, &str) + Send + Sync>;

/// Remote endpoints used by the service. [`Endpoints::default`] points at the real services;
/// override them (tests, staging mirrors) with [`ContentService::with_endpoints`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// valorant-api.com agents list.
    pub valorant_agents: String,
    /// Freesound API v2 base URL, without a trailing slash.
    pub freesound_api: String,
    /// GitHub "latest release" API endpoint for yt-dlp.
    pub ytdlp_latest_release: String,
    /// Valorant Wiki MediaWiki API (`api.php`); quotes pages are read with `action=parse`.
    pub valorant_wiki_api: String,
    /// Voice-line audio must start with this URL (the wiki's CDN folder, ending in `/`).
    pub valorant_wiki_audio: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            valorant_agents: "https://valorant-api.com/v1/agents?isPlayableCharacter=true".into(),
            freesound_api: "https://freesound.org/apiv2".into(),
            ytdlp_latest_release: "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest".into(),
            valorant_wiki_api: "https://valorant.fandom.com/api.php".into(),
            valorant_wiki_audio: "https://static.wikia.nocookie.net/valorant/".into(),
        }
    }
}

/// Explore/content service. Cheap to share behind an `Arc`; every method takes `&self`.
pub struct ContentService {
    config: ContentConfig,
    endpoints: Endpoints,
    client: reqwest::Client,
    /// For voice-line audio: follows redirects only within [`Endpoints::valorant_wiki_audio`].
    wiki_audio_client: reqwest::Client,
    feed: RwLock<feed::FeedState>,
    /// `PATH` used for tool lookup (captured at construction).
    search_path: Option<OsString>,
    /// Parsed Valorant Wiki quotes pages (30 min).
    wiki_cache: wiki::WikiCache,
}

impl ContentService {
    /// Create the service: makes `cache_dir`/`tools_dir` and loads the cached remote registry
    /// (so a remote kill-switch keeps working offline).
    pub fn new(config: ContentConfig) -> Result<Self> {
        std::fs::create_dir_all(&config.cache_dir)?;
        std::fs::create_dir_all(&config.tools_dir)?;
        let client = http::build_client(&config.user_agent)?;
        let endpoints = Endpoints::default();
        let wiki_audio_client = http::build_restricted_client(&config.user_agent, &wiki::audio_prefix(&endpoints))?;
        let feed_url = config.remote_feed_url.as_deref().map(str::trim).filter(|u| !u.is_empty());
        let feed = feed::FeedState::from_cache(&config.cache_dir, feed_url);
        Ok(Self {
            config,
            endpoints,
            client,
            wiki_audio_client,
            feed: RwLock::new(feed),
            search_path: std::env::var_os("PATH"),
            wiki_cache: wiki::WikiCache::default(),
        })
    }

    /// Replace the remote endpoints (tests, mirrors).
    pub fn with_endpoints(mut self, endpoints: Endpoints) -> Self {
        match http::build_restricted_client(&self.config.user_agent, &wiki::audio_prefix(&endpoints)) {
            Ok(client) => self.wiki_audio_client = client,
            // Keep the old client: it only follows redirects within the old (stricter or equal) prefix.
            Err(e) => tracing::warn!("couldn't rebuild the wiki audio client: {e}"),
        }
        self.endpoints = endpoints;
        self
    }

    /// The configuration this service was created with.
    pub fn config(&self) -> &ContentConfig {
        &self.config
    }

    /// The bundled source registry (`data/sources.yaml`).
    pub fn bundled_sources() -> Vec<SourceInfo> {
        data::bundled_sources().to_vec()
    }

    /// The bundled trending feed (`data/trending.yaml`), unfiltered.
    pub fn bundled_trending() -> Vec<TrendingItem> {
        data::bundled_trending().to_vec()
    }

    /// Bundled Valorant agent list (names, roles, ability names; no icons/audio).
    pub fn bundled_agents() -> Vec<ValorantAgent> {
        data::bundled_agents().to_vec()
    }

    /// Current registry: bundled entries overridden/extended by the remote feed (fetched this
    /// session or loaded from `cache_dir/feed.json`). Disabled sources are included.
    pub fn sources(&self) -> Vec<SourceInfo> {
        self.feed_state(|s| feed::merge_sources(data::bundled_sources(), s.remote.as_ref().map(|d| d.sources.as_slice())))
    }

    /// Look up one source of the current registry by id.
    pub fn source(&self, id: &str) -> Option<SourceInfo> {
        self.sources().into_iter().find(|s| s.id == id)
    }

    /// Trending + sources. `refresh` refetches the remote feed (falls back to cache, then bundled;
    /// `offline = true` when the remote couldn't be reached). Trending items of disabled or unknown
    /// sources are hidden.
    pub async fn explore_feed(&self, refresh: bool) -> ExploreFeed {
        self.explore_feed_impl(refresh).await
    }

    /// Agents from valorant-api.com when `use_api` (cached 24 h), else bundled. Falls back to a stale
    /// cache, then the bundled list, when the API is unreachable or the `valorant-api` source is disabled.
    pub async fn valorant_agents(&self, use_api: bool) -> Vec<ValorantAgent> {
        self.valorant_agents_impl(use_api).await
    }

    /// Voice lines of `agent` from its Valorant Wiki quotes page, in page order (cached for 30 min;
    /// `refresh` refetches). An agent without a quotes page has no lines. Fails with
    /// [`ContentError::SourceDisabled`] when the `valorant-wiki` source is switched off,
    /// [`ContentError::Network`] when the wiki can't be reached and [`ContentError::Parse`] when the
    /// page no longer has the expected layout.
    pub async fn agent_voice_lines(&self, agent: &ValorantAgent, refresh: bool) -> Result<AgentVoiceLines> {
        self.agent_voice_lines_impl(agent, refresh).await
    }

    /// The audio of one line (by [`VoiceLine::id`](sounder_model::VoiceLine)), for previews. At most
    /// [`wiki::MAX_VOICE_LINE_BYTES`]; must be audio. Redirects are only followed within the
    /// wiki's audio folder.
    pub async fn voice_line_audio(&self, agent: &ValorantAgent, line_id: &str) -> Result<Vec<u8>> {
        self.voice_line_audio_impl(agent, line_id).await
    }

    /// Download `line` (as listed by [`agent_voice_lines`](Self::agent_voice_lines) for `agent`)
    /// into `dest_dir` with its provenance, attribution and tags. The page isn't fetched again;
    /// the line's audio URL must be under the wiki's audio folder, redirects are only followed
    /// within it, and the download gives up after a minute.
    pub async fn download_voice_line(&self, agent: &ValorantAgent, line: &VoiceLine, dest_dir: &Path) -> Result<DownloadedAudio> {
        self.download_voice_line_impl(agent, line, dest_dir).await
    }

    /// Freesound text search (API v2), 1-based `page`, 30 per page, clips of 0–30 s.
    pub async fn freesound_search(&self, api_key: &str, query: &str, page: u32) -> Result<FreesoundPage> {
        self.freesound_search_impl(api_key, query, page).await
    }

    /// Download a Freesound sound's HQ MP3 preview into `dest_dir` (license + attribution filled in).
    pub async fn freesound_download(&self, api_key: &str, sound_id: u64, dest_dir: &Path) -> Result<DownloadedAudio> {
        self.freesound_download_impl(api_key, sound_id, dest_dir).await
    }

    /// Classify a URL (which importer, which source, blocked?) and fetch its title when cheap.
    pub async fn inspect_url(&self, url: &str, tools: &ToolPaths) -> UrlInspection {
        self.inspect_url_impl(url, tools).await
    }

    /// Download the audio behind `url` into `dest_dir`. Max 60 s of audio / 50 MB.
    ///
    /// Freesound pages return [`ContentError::ApiKeyRequired`]: use [`freesound_sound_id`] +
    /// [`ContentService::freesound_download`] instead.
    pub async fn download_url(&self, url: &str, tools: &ToolPaths, dest_dir: &Path, progress: Option<ProgressFn>) -> Result<DownloadedAudio> {
        self.download_url_impl(url, tools, dest_dir, progress.as_ref()).await
    }

    /// Locate yt-dlp, ffmpeg and whisper.cpp. `found` means the tool is usable: yt-dlp/ffmpeg ran
    /// `--version`/`-version` successfully; whisper needs both `whisper-cli` and a model.
    /// `path` is reported whenever the executable was located, even if it isn't usable.
    pub async fn tool_status(&self, tools: &ToolPaths) -> ToolStatus {
        self.tool_status_impl(tools).await
    }

    /// Download the latest yt-dlp release binary into `tools_dir` (GitHub releases, SHA-256 verified
    /// against the release's `SHA2-256SUMS`). Replaces an older managed copy. Returns the binary path.
    pub async fn install_ytdlp(&self) -> Result<PathBuf> {
        self.install_ytdlp_impl().await
    }

    /// Transcribe a 16 kHz mono WAV with whisper.cpp
    /// (`whisper-cli -m <model> -f <wav> -l auto -nt -np -otxt -of <tmp>`, 180 s limit). Returns the trimmed text
    /// (segments joined with spaces, `[BLANK_AUDIO]` removed).
    pub async fn transcribe(&self, wav_16k: &Path, tools: &ToolPaths) -> Result<String> {
        self.transcribe_impl(wav_16k, tools).await
    }

    fn feed_state<R>(&self, f: impl FnOnce(&feed::FeedState) -> R) -> R {
        let guard = self.feed.read().unwrap_or_else(|e| e.into_inner());
        f(&guard)
    }

    fn feed_state_mut<R>(&self, f: impl FnOnce(&mut feed::FeedState) -> R) -> R {
        let mut guard = self.feed.write().unwrap_or_else(|e| e.into_inner());
        f(&mut guard)
    }
}
