//! Persisted user settings. Stored as one JSON document; unknown/missing fields fall back to defaults.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{DEFAULT_DECK_PORT, DEFAULT_LIMITER_CEILING_DB, DEFAULT_TARGET_LUFS, PresetId, ProfileId};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "export-ts", ts(export))]
#[derive(Default)]
pub struct Settings {
    pub audio: AudioSettings,
    pub voice: VoiceSettings,
    pub playback: PlaybackSettings,
    pub library: LibrarySettings,
    pub deck: DeckSettings,
    pub hotkeys: GlobalHotkeySettings,
    pub integrations: IntegrationSettings,
    pub ui: UiSettings,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct AudioSettings {
    /// Physical microphone (device name). `None` = system default input.
    pub input_device: Option<String>,
    /// Virtual cable playback endpoint that games/Discord read as a mic
    /// (e.g. "CABLE Input (VB-Audio Virtual Cable)"). `None` = auto-detect.
    pub virtual_output_device: Option<String>,
    /// Headphones for monitoring. `None` = system default output.
    pub monitor_device: Option<String>,
    pub noise_suppression: bool,
    /// Gain applied to the raw mic before the FX chain.
    pub mic_gain_db: f32,
    pub gate_mode: GateMode,
    /// Voice-activity threshold used by [`GateMode::VoiceActivity`], dBFS.
    pub vad_threshold_db: f32,
    /// Keep the gate open this long after PTT release / voice stops, ms.
    pub gate_release_ms: u32,
    /// Hear clips in the monitor output.
    pub monitor_clips: bool,
    /// "Hear myself": processed voice in the monitor output.
    pub monitor_voice: bool,
    pub monitor_volume_db: f32,
    /// Level of the soundboard bus in the virtual mic.
    pub soundboard_volume_db: f32,
    /// Level of the voice bus in the virtual mic.
    pub voice_volume_db: f32,
    pub mic_muted: bool,
    pub ducking_enabled: bool,
    /// How far to duck the voice while a clip plays, dB (positive number).
    pub ducking_db: f32,
    /// Output limiter ceiling. Always on; `allow_loud_clips` raises it to -0.1 dBTP but never disables it.
    pub limiter_ceiling_db: f32,
    pub allow_loud_clips: bool,
    /// Requested device buffer, ms (WASAPI shared mode). Lower = less latency, more risk of crackles.
    pub buffer_ms: u32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            input_device: None,
            virtual_output_device: None,
            monitor_device: None,
            noise_suppression: true,
            mic_gain_db: 0.0,
            gate_mode: GateMode::SounderPtt,
            vad_threshold_db: -45.0,
            gate_release_ms: 150,
            monitor_clips: true,
            monitor_voice: false,
            monitor_volume_db: -6.0,
            soundboard_volume_db: -3.0,
            voice_volume_db: 0.0,
            mic_muted: false,
            ducking_enabled: false,
            ducking_db: 6.0,
            limiter_ceiling_db: DEFAULT_LIMITER_CEILING_DB,
            allow_loud_clips: false,
            buffer_ms: 10,
        }
    }
}

/// How the physical mic is gated before it reaches the virtual mic (PRD FR-3.6).
/// Soundboard clips are never gated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum GateMode {
    /// Recommended: game/Discord on Open Mic; Sounder's PTT key opens the mic.
    #[default]
    SounderPtt,
    /// Mic always passes (game PTT passthrough: clips are heard only while the game's PTT is held).
    AlwaysOpen,
    /// Mic opens when the voice level exceeds `vad_threshold_db`.
    VoiceActivity,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct VoiceSettings {
    pub fx_enabled: bool,
    pub active_preset_id: PresetId,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self { fx_enabled: false, active_preset_id: "p_female_natural".into() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct PlaybackSettings {
    /// Maximum simultaneous clips (PRD FR-3.3: up to 8).
    pub max_polyphony: u32,
    pub spam_guard: SpamGuard,
}

impl Default for PlaybackSettings {
    fn default() -> Self {
        Self { max_polyphony: 8, spam_guard: SpamGuard::default() }
    }
}

/// Clip rate limiting (PRD §11.3). Panic/stop are never limited.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct SpamGuard {
    pub enabled: bool,
    /// Minimum time between two clip starts, ms.
    pub min_interval_ms: u32,
    pub max_per_minute: u32,
}

impl Default for SpamGuard {
    fn default() -> Self {
        Self { enabled: true, min_interval_ms: 2000, max_per_minute: 10 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct LibrarySettings {
    pub target_lufs: f32,
    pub show_explicit: bool,
    pub show_ear_rape: bool,
    /// Show `misleading` clips even in competitive profiles.
    pub show_misleading_in_competitive: bool,
    pub auto_trim_silence: bool,
    /// LRU cache budget for decoded clip audio, MiB.
    pub audio_cache_mb: u32,
}

impl Default for LibrarySettings {
    fn default() -> Self {
        Self {
            target_lufs: DEFAULT_TARGET_LUFS,
            show_explicit: false,
            show_ear_rape: false,
            show_misleading_in_competitive: false,
            auto_trim_silence: true,
            audio_cache_mb: 256,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct DeckSettings {
    /// The LAN server only listens while enabled **and** at least one device is paired or pairing is open.
    pub enabled: bool,
    pub port: u16,
    /// Shown on the phone; defaults to the computer name.
    pub server_name: Option<String>,
    /// Include the Favorites page first on the deck.
    pub favorites_page: bool,
    /// Add one page per Valorant agent that has clips.
    pub agent_pages: bool,
}

impl Default for DeckSettings {
    fn default() -> Self {
        Self { enabled: true, port: DEFAULT_DECK_PORT, server_name: None, favorites_page: true, agent_pages: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct GlobalHotkeySettings {
    /// Sounder push-to-talk (held = mic open). Default Mouse4 isn't expressible as an accelerator,
    /// so the default is a keyboard key unlikely to collide with games.
    pub push_to_talk: Option<String>,
    /// Stops all clips, bypasses FX, mutes the soundboard. Highest priority (PRD FR-5.6).
    pub panic: Option<String>,
    pub toggle_fx: Option<String>,
    pub stop_all: Option<String>,
    pub toggle_mic_mute: Option<String>,
    /// Hold to hear the dry voice (A/B compare).
    pub ab_compare: Option<String>,
    /// Auto-press the game's PTT while clips play (PRD FR-3.6, disabled by default, never in competitive profiles).
    pub auto_press_game_ptt: Option<String>,
}

impl Default for GlobalHotkeySettings {
    fn default() -> Self {
        Self {
            push_to_talk: Some("CapsLock".into()),
            panic: Some("CommandOrControl+Shift+Backspace".into()),
            toggle_fx: Some("CommandOrControl+Shift+F".into()),
            stop_all: Some("CommandOrControl+Shift+S".into()),
            toggle_mic_mute: Some("CommandOrControl+Shift+M".into()),
            ab_compare: None,
            auto_press_game_ptt: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct IntegrationSettings {
    /// Freesound API token (https://freesound.org/apiv2/apply). Needed for Explore → Freesound search.
    pub freesound_api_key: Option<String>,
    /// Override path to yt-dlp; default = app data `tools/` dir, then PATH.
    pub ytdlp_path: Option<String>,
    pub ffmpeg_path: Option<String>,
    /// whisper.cpp CLI (`whisper-cli`) + model for import-time transcription (optional).
    pub whisper_cli_path: Option<String>,
    pub whisper_model_path: Option<String>,
    /// Fetch the Valorant agent list/icons from valorant-api.com (unofficial, not affiliated with Riot).
    pub valorant_api_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "export-ts", ts(export))]
pub struct UiSettings {
    pub onboarding_complete: bool,
    pub library_view: LibraryView,
    pub tile_size: u32,
    /// Manually pinned profile; `None` = auto-detect from the foreground app.
    pub pinned_profile_id: Option<ProfileId>,
    pub start_minimized: bool,
    pub close_to_tray: bool,
    /// Look for a new release on GitHub shortly after startup.
    pub check_for_updates: bool,
    /// The user acknowledged the personal-use notice for Valorant Wiki voice lines (shown once, before the first add).
    pub valorant_lines_notice_accepted: bool,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            onboarding_complete: false,
            library_view: LibraryView::Grid,
            tile_size: 112,
            pinned_profile_id: None,
            start_minimized: false,
            close_to_tray: true,
            check_for_updates: true,
            valorant_lines_notice_accepted: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "export-ts", ts(export))]
pub enum LibraryView {
    #[default]
    Grid,
    List,
}
