use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{ClipId, Facet};

/// A sound in the library. Audio edits are **non-destructive**: the original file is kept and
/// trim/fade/speed/pitch/gain are applied when the clip is rendered for playback (PRD FR-3.2, FR-3.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct Clip {
    pub id: ClipId,
    pub name: String,
    /// File name inside the library's `clips/` directory.
    pub file_name: String,
    /// Duration of the full source file in ms (before trim/speed).
    pub source_duration_ms: u32,
    /// Duration after trim and speed are applied, in ms. This is what users see.
    pub duration_ms: u32,
    pub source_sample_rate: u32,
    pub source_channels: u16,
    /// Integrated loudness of the source (LUFS), measured at import.
    pub lufs: Option<f32>,
    /// True peak of the source (dBTP), measured at import.
    pub peak_dbtp: Option<f32>,
    /// Gain that brings the source to the library loudness target (dB). Applied before `settings.volume_db`.
    pub norm_gain_db: f32,
    #[ts(type = "number")]
    pub created_at: i64,
    pub play_count: u32,
    #[ts(type = "number | null")]
    pub last_played_at: Option<i64>,
    pub is_favorite: bool,
    /// Position among favorites (ascending). `None` when not a favorite.
    pub favorite_order: Option<i32>,
    pub content_rating: ContentRating,
    pub loudness_profile: LoudnessProfile,
    /// Fair-play flag (PRD §8.2): clips that can mislead players (fake spike beeps, fake footsteps).
    /// Hidden from competitive profiles and the in-game deck unless the user opts in.
    pub misleading: bool,
    /// Optional transcript (whisper.cpp or manual), included in full-text search.
    pub transcript: Option<String>,
    /// Stored facet tags. Only non-derived facets appear here (see [`Facet::is_derived`]).
    pub tags: BTreeMap<Facet, Vec<String>>,
    pub provenance: Option<Provenance>,
    pub settings: ClipSettings,
}

/// Per-clip playback settings (PRD FR-3.3, FR-3.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct ClipSettings {
    /// User volume, -24..=+6 dB, applied after normalization.
    pub volume_db: f32,
    /// Playback speed (tape-style: also changes pitch unless `pitch_st` compensates), 0.5..=2.0.
    pub speed: f32,
    /// Pitch shift in semitones (duration preserved), -12..=12.
    pub pitch_st: f32,
    /// Trim start within the source, ms.
    pub start_ms: u32,
    /// Trim end within the source, ms. `None` = end of file.
    pub end_ms: Option<u32>,
    pub fade_in_ms: u32,
    pub fade_out_ms: u32,
    pub playback_mode: PlaybackMode,
    pub overlap: OverlapPolicy,
    /// Tile color, `#rrggbb`.
    pub color: String,
    /// Tile emoji/icon (a single grapheme).
    pub emoji: String,
    /// Route the clip through the active voice FX chain instead of straight to the mixer.
    pub apply_voice_fx: bool,
}

impl Default for ClipSettings {
    fn default() -> Self {
        Self {
            volume_db: 0.0,
            speed: 1.0,
            pitch_st: 0.0,
            start_ms: 0,
            end_ms: None,
            fade_in_ms: 5,
            fade_out_ms: 10,
            playback_mode: PlaybackMode::PlayRestart,
            overlap: OverlapPolicy::Overlap,
            color: "#5b6cff".into(),
            emoji: "🔊".into(),
            apply_voice_fx: false,
        }
    }
}

/// What pressing the trigger again does while the clip is playing (PRD FR-3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum PlaybackMode {
    /// Press again restarts the clip.
    #[default]
    PlayRestart,
    /// Press again stops the clip.
    PlayStop,
    /// Plays only while the trigger is held (needs press + release events).
    HoldToPlay,
    /// Loops until stopped; press again stops.
    Loop,
}

/// What happens to other playing clips when this clip starts (PRD FR-3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum OverlapPolicy {
    /// Play on top of others (engine polyphony limit applies, default 8).
    #[default]
    Overlap,
    /// Stop every other clip first.
    StopOthers,
    /// Wait until the currently playing clips finish.
    Queue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum ContentRating {
    #[default]
    Clean,
    Mild,
    /// Hidden unless `LibrarySettings::show_explicit`.
    Explicit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum LoudnessProfile {
    #[default]
    Normal,
    /// Bass-boosted / intentionally loud but still normalized.
    Loud,
    /// "Ear-rape" style clips; hidden unless `LibrarySettings::show_ear_rape`. The limiter still applies.
    EarRape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum License {
    Cc0,
    CcBy,
    CcByNc,
    /// Pixabay Content License.
    Pixabay,
    /// Generated by Sounder itself (starter pack) — CC0.
    Generated,
    /// Imported by the user for personal use; rights are the user's responsibility.
    PersonalUse,
    #[default]
    Unknown,
}

/// Where a clip came from (PRD §7.3 per-clip provenance).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct Provenance {
    /// Id from the source registry (`sources.yaml`), e.g. `myinstants`, `freesound`, `local`, `starter-pack`.
    pub source_id: String,
    pub source_url: Option<String>,
    pub license: License,
    /// Attribution string to show in Credits (required for CC-BY).
    pub attribution: Option<String>,
    #[ts(type = "number")]
    pub imported_at: i64,
}

/// Partial update for a clip. `None` fields are left unchanged.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct ClipPatch {
    pub name: Option<String>,
    pub settings: Option<ClipSettings>,
    pub content_rating: Option<ContentRating>,
    pub loudness_profile: Option<LoudnessProfile>,
    pub misleading: Option<bool>,
    pub transcript: Option<String>,
    /// Replaces the values of each listed facet. Facets not listed are unchanged; an empty list clears the facet.
    pub tags: Option<BTreeMap<Facet, Vec<String>>>,
    pub provenance: Option<Provenance>,
}

/// Options for importing audio into the library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct ImportOptions {
    /// Display name; defaults to a cleaned-up file name / source title.
    pub name: Option<String>,
    /// Initial tags (merged with auto-tags).
    pub tags: BTreeMap<Facet, Vec<String>>,
    pub trim_silence: bool,
    /// Silence threshold for auto-trim, dBFS.
    pub silence_threshold_db: f32,
    pub normalize: bool,
    pub source_id: String,
    pub source_url: Option<String>,
    pub license: License,
    pub attribution: Option<String>,
    /// Run automatic tagging heuristics (PRD §8.3).
    pub auto_tag: bool,
    pub emoji: Option<String>,
    pub color: Option<String>,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            name: None,
            tags: BTreeMap::new(),
            trim_silence: true,
            silence_threshold_db: -50.0,
            normalize: true,
            source_id: "local".into(),
            source_url: None,
            license: License::PersonalUse,
            attribution: None,
            auto_tag: true,
            emoji: None,
            color: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct ImportResult {
    /// The input (path or URL) this result belongs to.
    pub input: String,
    pub clip: Option<Clip>,
    pub error: Option<String>,
    /// Non-fatal notes, e.g. "clipped peaks detected", "trimmed 420 ms of silence".
    pub warnings: Vec<String>,
}

/// Progress of a long-running import (URL download, pack import), emitted as `app://import-progress`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct ImportProgress {
    /// Path or URL being imported (matches [`ImportResult::input`]).
    pub input: String,
    pub stage: ImportStage,
    /// 0..=1 when known.
    pub fraction: Option<f32>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum ImportStage {
    Resolving,
    Downloading,
    Decoding,
    Analyzing,
    Transcribing,
    Done,
    Failed,
}
