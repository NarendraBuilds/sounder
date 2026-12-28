//! Pure playback rules shared by every trigger: playback-mode decisions (PRD FR-3.3) and
//! fair-play / visibility filtering (PRD §11.2–11.3).

use sounder_model::{Clip, ContentRating, LibrarySettings, LoudnessProfile, PlaybackMode, Profile, Visibility};

/// Who asked to play a clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// A tile in the desktop UI.
    Ui,
    /// A single-step hotkey (behaves like a tile press).
    Hotkey,
    /// The Android deck.
    Deck,
    /// A step of a multi-step macro (admitted once for the whole macro).
    Macro,
}

impl Origin {
    /// Whether this press goes through the spam guard.
    pub fn guarded(self) -> bool {
        !matches!(self, Origin::Macro)
    }
}

/// What a press does given the clip's mode and whether it is already playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PressDecision {
    /// Start a new voice.
    Start,
    /// Stop the clip's voices, then start a new one.
    Restart,
    /// Stop the clip (PlayStop / Loop pressed while playing). Not rate-limited.
    StopToggle,
}

/// Decide what a press does.
pub fn decide_press(mode: PlaybackMode, playing: bool) -> PressDecision {
    match (mode, playing) {
        (PlaybackMode::PlayStop | PlaybackMode::Loop, true) => PressDecision::StopToggle,
        (PlaybackMode::PlayRestart | PlaybackMode::HoldToPlay, true) => PressDecision::Restart,
        (_, false) => PressDecision::Start,
    }
}

/// Visibility for the given library settings and active profile.
pub fn visibility_for(lib: &LibrarySettings, profile: Option<&Profile>) -> Visibility {
    Visibility {
        show_explicit: lib.show_explicit,
        show_ear_rape: lib.show_ear_rape,
        hide_misleading: profile.is_some_and(|p| p.competitive) && !lib.show_misleading_in_competitive,
    }
}

/// Why a clip may not be played under `vis`, or `None` when it may.
pub fn blocked_reason(clip: &Clip, vis: &Visibility) -> Option<String> {
    if clip.content_rating == ContentRating::Explicit && !vis.show_explicit {
        return Some("Explicit clips are hidden. Enable them in Settings → Library.".into());
    }
    if clip.loudness_profile == LoudnessProfile::EarRape && !vis.show_ear_rape {
        return Some("Ear-rape clips are hidden. Enable them in Settings → Library.".into());
    }
    if clip.misleading && vis.hide_misleading {
        return Some("Misleading clips are disabled in competitive profiles (fair play).".into());
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use sounder_model::{ClipSettings, builtin_profiles};
    use std::collections::BTreeMap;

    pub(crate) fn clip(id: &str) -> Clip {
        Clip {
            id: id.into(),
            name: format!("Clip {id}"),
            file_name: format!("{id}.wav"),
            source_duration_ms: 1000,
            duration_ms: 1000,
            source_sample_rate: 48_000,
            source_channels: 1,
            lufs: None,
            peak_dbtp: None,
            norm_gain_db: 0.0,
            created_at: 0,
            play_count: 0,
            last_played_at: None,
            is_favorite: false,
            favorite_order: None,
            content_rating: ContentRating::Clean,
            loudness_profile: LoudnessProfile::Normal,
            misleading: false,
            transcript: None,
            tags: BTreeMap::new(),
            provenance: None,
            settings: ClipSettings::default(),
        }
    }

    #[test]
    fn press_decisions() {
        use PlaybackMode::*;
        assert_eq!(decide_press(PlayRestart, false), PressDecision::Start);
        assert_eq!(decide_press(PlayRestart, true), PressDecision::Restart);
        assert_eq!(decide_press(PlayStop, true), PressDecision::StopToggle);
        assert_eq!(decide_press(PlayStop, false), PressDecision::Start);
        assert_eq!(decide_press(Loop, true), PressDecision::StopToggle);
        assert_eq!(decide_press(Loop, false), PressDecision::Start);
        assert_eq!(decide_press(HoldToPlay, true), PressDecision::Restart);
        assert_eq!(decide_press(HoldToPlay, false), PressDecision::Start);
    }

    #[test]
    fn origin_guarding() {
        assert!(Origin::Ui.guarded());
        assert!(Origin::Hotkey.guarded());
        assert!(Origin::Deck.guarded());
        assert!(!Origin::Macro.guarded());
    }

    #[test]
    fn visibility_from_settings_and_profile() {
        let profiles = builtin_profiles();
        let valorant = profiles.iter().find(|p| p.id == sounder_model::VALORANT_PROFILE_ID);
        let default = profiles.iter().find(|p| p.id == sounder_model::DEFAULT_PROFILE_ID);
        let mut lib = LibrarySettings::default();
        assert!(visibility_for(&lib, valorant).hide_misleading);
        assert!(!visibility_for(&lib, default).hide_misleading);
        assert!(!visibility_for(&lib, None).hide_misleading);
        lib.show_misleading_in_competitive = true;
        lib.show_explicit = true;
        let v = visibility_for(&lib, valorant);
        assert!(!v.hide_misleading);
        assert!(v.show_explicit);
        assert!(!v.show_ear_rape);
    }

    #[test]
    fn blocking_rules() {
        let open = Visibility { show_explicit: true, show_ear_rape: true, hide_misleading: false };
        let strict = Visibility { show_explicit: false, show_ear_rape: false, hide_misleading: true };
        let mut c = clip("c_1");
        assert!(blocked_reason(&c, &strict).is_none());
        c.content_rating = ContentRating::Explicit;
        assert!(blocked_reason(&c, &strict).is_some_and(|r| r.contains("Explicit")));
        assert!(blocked_reason(&c, &open).is_none());
        c.content_rating = ContentRating::Mild;
        c.loudness_profile = LoudnessProfile::EarRape;
        assert!(blocked_reason(&c, &strict).is_some_and(|r| r.contains("Ear-rape")));
        c.loudness_profile = LoudnessProfile::Loud;
        c.misleading = true;
        assert!(blocked_reason(&c, &strict).is_some_and(|r| r.contains("fair play")));
        assert!(blocked_reason(&c, &open).is_none());
    }
}
