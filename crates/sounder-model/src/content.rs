//! Explore tab / content sources (PRD §6.7, §7).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{Facet, License};
use std::collections::BTreeMap;

/// How Sounder integrates with a source (PRD §7 "integration mode").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum IntegrationMode {
    /// Official programmatic access (Freesound API, valorant-api.com metadata).
    Api,
    /// The user imports single items by URL for personal use (yt-dlp / direct download / page parse).
    UrlImport,
    /// Used only to curate the trending feed; nothing is downloaded from it.
    Reference,
    /// Explicitly unsupported (e.g. extracting game files).
    Unsupported,
}

/// One entry of the source registry (`sources.yaml`, PRD §7.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct SourceInfo {
    pub id: String,
    pub name: String,
    pub url: String,
    pub description: String,
    pub mode: IntegrationMode,
    /// Default license assigned to clips imported from this source.
    pub license: License,
    pub tos_url: Option<String>,
    /// ISO date the entry was last verified (YYYY-MM-DD).
    pub verified_at: String,
    /// Remote kill-switch: disabled sources are hidden and their importers refuse to run.
    pub enabled: bool,
    pub notes: Option<String>,
    /// Facets suggested for clips imported from this source.
    pub default_tags: BTreeMap<Facet, Vec<String>>,
}

/// A curated "trending" entry: metadata + link only, never hosted audio (PRD FR-7.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct TrendingItem {
    pub id: String,
    pub title: String,
    pub source_id: String,
    /// Page the user opens / imports from.
    pub url: String,
    pub tags: BTreeMap<Facet, Vec<String>>,
    /// e.g. "2026-W51" or "classic".
    pub trend_period: String,
    pub description: Option<String>,
    pub emoji: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct ExploreFeed {
    /// ISO date of the feed.
    pub updated_at: String,
    pub trending: Vec<TrendingItem>,
    pub sources: Vec<SourceInfo>,
    /// True when the remote feed could not be fetched and the bundled copy is shown.
    pub offline: bool,
}

/// Freesound search hit (official API, CC-licensed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct FreesoundHit {
    #[ts(type = "number")]
    pub id: u64,
    pub name: String,
    pub username: String,
    pub duration_s: f32,
    pub license: License,
    pub license_url: String,
    /// HQ MP3 preview URL (downloadable with a token, no OAuth needed).
    pub preview_url: String,
    pub page_url: String,
    pub tags: Vec<String>,
    /// Attribution string to store with the clip.
    pub attribution: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct FreesoundPage {
    pub count: u32,
    pub page: u32,
    pub hits: Vec<FreesoundHit>,
}

/// Valorant agent metadata (from valorant-api.com when enabled, else the bundled list).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct ValorantAgent {
    /// Facet id, e.g. `kay-o`.
    pub id: String,
    pub name: String,
    /// duelist | initiator | controller | sentinel
    pub role: String,
    pub uuid: Option<String>,
    /// Remote icon URL (fetched at runtime only; never bundled — PRD §11.1).
    pub icon_url: Option<String>,
    /// Ability names by slot (Ability1, Ability2, Grenade, Ultimate, Passive), used for auto-tagging.
    pub abilities: Vec<AgentAbility>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct AgentAbility {
    pub slot: String,
    pub name: String,
}

/// External helper tools (yt-dlp, ffmpeg, whisper.cpp).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct ToolStatus {
    pub ytdlp: ToolInfo,
    pub ffmpeg: ToolInfo,
    pub whisper: ToolInfo,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct ToolInfo {
    pub found: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    /// Can Sounder download/update it automatically (yt-dlp: yes).
    pub installable: bool,
}

/// What a URL resolves to before import (shown in the import dialog for confirmation).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct UrlInspection {
    pub url: String,
    pub source_id: String,
    pub title: Option<String>,
    pub method: UrlImportMethod,
    /// Source disabled via the registry kill-switch, or tool missing.
    pub blocked_reason: Option<String>,
    /// Personal-use reminder shown before downloading (PRD FR-7.3).
    pub rights_notice: String,
    pub suggested_tags: BTreeMap<Facet, Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum UrlImportMethod {
    /// Plain audio file URL (mp3/wav/ogg/flac/m4a).
    Direct,
    /// Myinstants button page: the page's `/media/sounds/*.mp3` link is downloaded.
    Myinstants,
    /// yt-dlp (YouTube, TikTok, Instagram, Reddit, X …).
    YtDlp,
    /// Freesound sound page (API, needs key).
    Freesound,
    Unsupported,
}
