//! What changed between two settings documents (so `update_settings` applies only that), and
//! sanitizing of values coming from the UI or a hand-edited `settings.json`.

use sounder_model::{DEFAULT_DECK_PORT, Settings};

/// Lowest volume the UI can set, dB.
pub const MIN_VOLUME_DB: f32 = -60.0;
/// Highest volume the UI can set, dB.
pub const MAX_VOLUME_DB: f32 = 12.0;
/// Polyphony bounds.
pub const MAX_POLYPHONY: u32 = 64;

/// Which subsystems must react to a settings change.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SettingsDiff {
    /// Anything in `audio` (devices, gate, NS, ducking, limiter, monitor flags, buffer, gains).
    pub audio: bool,
    /// `audio.mic_muted`.
    pub mic_muted: bool,
    /// One of the three bus volumes.
    pub volumes: bool,
    /// `playback.max_polyphony`.
    pub polyphony: bool,
    /// `voice.fx_enabled`.
    pub fx_enabled: bool,
    /// `voice.active_preset_id`.
    pub preset: bool,
    /// Built-in shortcuts.
    pub hotkeys: bool,
    /// `deck.enabled`.
    pub deck_enabled: bool,
    /// Port or server name (restart the server).
    pub deck_restart: bool,
    /// Favorites/agent page switches (rebuild deck pages).
    pub deck_pages: bool,
    /// Explicit / ear-rape / misleading visibility.
    pub visibility: bool,
    /// Valorant API opt-in.
    pub agents: bool,
    /// `ui.pinned_profile_id`.
    pub pinned_profile: bool,
    /// Spam guard parameters.
    pub spam_guard: bool,
}

impl SettingsDiff {
    /// Compare two documents.
    pub fn between(old: &Settings, new: &Settings) -> Self {
        let (oa, na) = (&old.audio, &new.audio);
        let (ol, nl) = (&old.library, &new.library);
        let (od, nd) = (&old.deck, &new.deck);
        Self {
            audio: oa != na,
            mic_muted: oa.mic_muted != na.mic_muted,
            volumes: oa.soundboard_volume_db != na.soundboard_volume_db
                || oa.voice_volume_db != na.voice_volume_db
                || oa.monitor_volume_db != na.monitor_volume_db,
            polyphony: old.playback.max_polyphony != new.playback.max_polyphony,
            fx_enabled: old.voice.fx_enabled != new.voice.fx_enabled,
            preset: old.voice.active_preset_id != new.voice.active_preset_id,
            hotkeys: old.hotkeys != new.hotkeys,
            deck_enabled: od.enabled != nd.enabled,
            deck_restart: od.port != nd.port || od.server_name != nd.server_name,
            deck_pages: od.favorites_page != nd.favorites_page || od.agent_pages != nd.agent_pages,
            visibility: ol.show_explicit != nl.show_explicit
                || ol.show_ear_rape != nl.show_ear_rape
                || ol.show_misleading_in_competitive != nl.show_misleading_in_competitive,
            agents: old.integrations.valorant_api_enabled != new.integrations.valorant_api_enabled,
            pinned_profile: old.ui.pinned_profile_id != new.ui.pinned_profile_id,
            spam_guard: old.playback.spam_guard != new.playback.spam_guard,
        }
    }

    /// True when nothing relevant changed.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

/// Clamp a bus volume to the supported range (non-finite → 0 dB).
pub fn clamp_volume(db: f32) -> f32 {
    finite_or(db, 0.0).clamp(MIN_VOLUME_DB, MAX_VOLUME_DB)
}

fn none_if_blank(v: &mut Option<String>) {
    if v.as_deref().is_some_and(|s| s.trim().is_empty()) {
        *v = None;
    }
}

/// Bring every value into its valid range. Never fails: bad values are replaced by safe ones.
pub fn sanitize(mut s: Settings) -> Settings {
    let defaults = Settings::default();
    let a = &mut s.audio;
    a.soundboard_volume_db = clamp_volume(a.soundboard_volume_db);
    a.voice_volume_db = clamp_volume(a.voice_volume_db);
    a.monitor_volume_db = clamp_volume(a.monitor_volume_db);
    a.mic_gain_db = finite_or(a.mic_gain_db, 0.0).clamp(-24.0, 24.0);
    a.vad_threshold_db = finite_or(a.vad_threshold_db, defaults.audio.vad_threshold_db).clamp(-90.0, 0.0);
    a.gate_release_ms = a.gate_release_ms.min(5_000);
    a.ducking_db = finite_or(a.ducking_db, defaults.audio.ducking_db).clamp(0.0, 40.0);
    a.limiter_ceiling_db = finite_or(a.limiter_ceiling_db, defaults.audio.limiter_ceiling_db).clamp(-24.0, -0.1);
    a.buffer_ms = a.buffer_ms.clamp(2, 200);
    none_if_blank(&mut a.input_device);
    none_if_blank(&mut a.virtual_output_device);
    none_if_blank(&mut a.monitor_device);

    s.playback.max_polyphony = s.playback.max_polyphony.clamp(1, MAX_POLYPHONY);
    if s.voice.active_preset_id.trim().is_empty() {
        s.voice.active_preset_id = defaults.voice.active_preset_id.clone();
    }
    s.library.target_lufs = finite_or(s.library.target_lufs, defaults.library.target_lufs).clamp(-40.0, -5.0);
    s.library.audio_cache_mb = s.library.audio_cache_mb.clamp(16, 4096);
    if s.deck.port < 1024 {
        s.deck.port = DEFAULT_DECK_PORT;
    }
    none_if_blank(&mut s.deck.server_name);
    let h = &mut s.hotkeys;
    for v in [
        &mut h.push_to_talk,
        &mut h.panic,
        &mut h.toggle_fx,
        &mut h.stop_all,
        &mut h.toggle_mic_mute,
        &mut h.ab_compare,
        &mut h.auto_press_game_ptt,
    ] {
        none_if_blank(v);
    }
    let i = &mut s.integrations;
    for v in [&mut i.freesound_api_key, &mut i.ytdlp_path, &mut i.ffmpeg_path, &mut i.whisper_cli_path, &mut i.whisper_model_path] {
        none_if_blank(v);
    }
    none_if_blank(&mut s.ui.pinned_profile_id);
    s.ui.tile_size = s.ui.tile_size.clamp(48, 320);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_settings_have_empty_diff() {
        let s = Settings::default();
        assert!(SettingsDiff::between(&s, &s.clone()).is_empty());
    }

    #[test]
    fn diff_flags() {
        let old = Settings::default();
        let mut new = old.clone();
        new.audio.mic_muted = true;
        let d = SettingsDiff::between(&old, &new);
        assert!(d.audio && d.mic_muted && !d.volumes);

        let mut new = old.clone();
        new.audio.monitor_volume_db = -12.0;
        new.playback.max_polyphony = 4;
        new.voice.fx_enabled = true;
        let d = SettingsDiff::between(&old, &new);
        assert!(d.volumes && d.polyphony && d.fx_enabled && !d.preset);

        let mut new = old.clone();
        new.deck.port = 50000;
        new.deck.agent_pages = false;
        new.library.show_explicit = true;
        new.integrations.valorant_api_enabled = true;
        new.ui.pinned_profile_id = Some("pr_cs2".into());
        new.hotkeys.ab_compare = Some("F9".into());
        new.playback.spam_guard.enabled = false;
        let d = SettingsDiff::between(&old, &new);
        assert!(d.deck_restart && d.deck_pages && !d.deck_enabled);
        assert!(d.visibility && d.agents && d.pinned_profile && d.hotkeys && d.spam_guard);
        assert!(!d.audio);

        let mut new = old.clone();
        new.deck.enabled = false;
        assert!(SettingsDiff::between(&old, &new).deck_enabled);
    }

    #[test]
    fn sanitize_clamps_and_cleans() {
        let mut s = Settings::default();
        s.audio.soundboard_volume_db = 99.0;
        s.audio.voice_volume_db = f32::NAN;
        s.audio.monitor_volume_db = -500.0;
        s.audio.buffer_ms = 0;
        s.audio.limiter_ceiling_db = 3.0;
        s.audio.input_device = Some("  ".into());
        s.playback.max_polyphony = 0;
        s.voice.active_preset_id = String::new();
        s.deck.port = 80;
        s.deck.server_name = Some(String::new());
        s.hotkeys.panic = Some(" ".into());
        s.integrations.freesound_api_key = Some(String::new());
        s.ui.pinned_profile_id = Some(String::new());
        s.ui.tile_size = 5000;
        let s = sanitize(s);
        assert_eq!(s.audio.soundboard_volume_db, MAX_VOLUME_DB);
        assert_eq!(s.audio.voice_volume_db, 0.0);
        assert_eq!(s.audio.monitor_volume_db, MIN_VOLUME_DB);
        assert_eq!(s.audio.buffer_ms, 2);
        assert!(s.audio.limiter_ceiling_db <= -0.1);
        assert!(s.audio.input_device.is_none());
        assert_eq!(s.playback.max_polyphony, 1);
        assert_eq!(s.voice.active_preset_id, "p_female_natural");
        assert_eq!(s.deck.port, DEFAULT_DECK_PORT);
        assert!(s.deck.server_name.is_none());
        assert!(s.hotkeys.panic.is_none());
        assert!(s.integrations.freesound_api_key.is_none());
        assert!(s.ui.pinned_profile_id.is_none());
        assert_eq!(s.ui.tile_size, 320);
    }

    #[test]
    fn sanitize_keeps_valid_defaults() {
        let s = Settings::default();
        assert_eq!(sanitize(s.clone()), s);
    }

    #[test]
    fn volume_clamp() {
        assert_eq!(clamp_volume(-3.0), -3.0);
        assert_eq!(clamp_volume(f32::INFINITY), 0.0);
        assert_eq!(clamp_volume(-90.0), MIN_VOLUME_DB);
    }
}
