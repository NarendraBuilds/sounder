//! Game-profile resolution (PRD FR-5.5): which profile is active given the pinned profile and
//! the foreground executable. Pure; the app core polls the foreground app once per second.

use sounder_model::{DEFAULT_PROFILE_ID, Profile, ProfileId};

/// File-name part of a process image path (`C:\Games\VALORANT.exe` → `VALORANT.exe`).
pub fn exe_file_name(path_or_name: &str) -> &str {
    let trimmed = path_or_name.trim();
    trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed)
}

/// First profile whose executable list matches `exe` (case-insensitive file-name comparison).
pub fn match_profile<'a>(profiles: &'a [Profile], exe: &str) -> Option<&'a Profile> {
    let name = exe_file_name(exe);
    if name.is_empty() {
        return None;
    }
    profiles
        .iter()
        .find(|p| p.exe_names.iter().any(|e| exe_file_name(e).eq_ignore_ascii_case(name)))
}

/// The resolved profile and whether it was chosen automatically.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    /// Active profile id.
    pub profile_id: ProfileId,
    /// `false` when a pinned profile is in effect.
    pub auto: bool,
}

/// Decide the active profile.
///
/// * A pinned profile that still exists always wins.
/// * Unknown foreground (detection unavailable) or Sounder itself in front → keep `current`.
/// * A matching profile → that profile; anything else → the default profile.
pub fn resolve_profile(
    profiles: &[Profile],
    pinned: Option<&str>,
    foreground: Option<&str>,
    current: &str,
    own_exe: Option<&str>,
) -> Resolution {
    if let Some(pin) = pinned
        && profiles.iter().any(|p| p.id == pin)
    {
        return Resolution { profile_id: pin.to_string(), auto: false };
    }
    let current_ok = profiles.iter().any(|p| p.id == current);
    let keep = || Resolution {
        profile_id: if current_ok { current.to_string() } else { DEFAULT_PROFILE_ID.to_string() },
        auto: true,
    };
    let Some(fg) = foreground.map(exe_file_name).filter(|f| !f.is_empty()) else {
        return keep();
    };
    if own_exe.map(exe_file_name).is_some_and(|own| own.eq_ignore_ascii_case(fg)) {
        return keep();
    }
    match match_profile(profiles, fg) {
        Some(p) => Resolution { profile_id: p.id.clone(), auto: true },
        None => Resolution { profile_id: DEFAULT_PROFILE_ID.to_string(), auto: true },
    }
}

/// Look a profile up by id.
pub fn find<'a>(profiles: &'a [Profile], id: &str) -> Option<&'a Profile> {
    profiles.iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sounder_model::{VALORANT_PROFILE_ID, builtin_profiles};

    #[test]
    fn file_names() {
        assert_eq!(exe_file_name(r"C:\Riot Games\VALORANT\VALORANT-Win64-Shipping.exe"), "VALORANT-Win64-Shipping.exe");
        assert_eq!(exe_file_name("/usr/bin/cs2.exe"), "cs2.exe");
        assert_eq!(exe_file_name("Discord.exe"), "Discord.exe");
        assert_eq!(exe_file_name("  "), "");
    }

    #[test]
    fn matching_is_case_insensitive() {
        let p = builtin_profiles();
        assert_eq!(match_profile(&p, "valorant-win64-shipping.EXE").map(|p| p.id.as_str()), Some(VALORANT_PROFILE_ID));
        assert_eq!(match_profile(&p, r"D:\Steam\cs2.exe").map(|p| p.id.as_str()), Some("pr_cs2"));
        assert_eq!(match_profile(&p, "r5apex_dx12.exe").map(|p| p.id.as_str()), Some("pr_apex"));
        assert!(match_profile(&p, "notepad.exe").is_none());
        assert!(match_profile(&p, "").is_none());
    }

    #[test]
    fn pinned_wins_when_it_exists() {
        let p = builtin_profiles();
        let r = resolve_profile(&p, Some("pr_cs2"), Some("VALORANT-Win64-Shipping.exe"), "pr_default", None);
        assert_eq!(r, Resolution { profile_id: "pr_cs2".into(), auto: false });
        // A pin to a deleted profile falls back to auto-detection.
        let r = resolve_profile(&p, Some("pr_gone"), Some("VALORANT-Win64-Shipping.exe"), "pr_default", None);
        assert_eq!(r, Resolution { profile_id: VALORANT_PROFILE_ID.into(), auto: true });
    }

    #[test]
    fn foreground_detection() {
        let p = builtin_profiles();
        let r = resolve_profile(&p, None, Some("cs2.exe"), "pr_default", None);
        assert_eq!(r.profile_id, "pr_cs2");
        let r = resolve_profile(&p, None, Some("chrome.exe"), "pr_cs2", None);
        assert_eq!(r.profile_id, DEFAULT_PROFILE_ID);
    }

    #[test]
    fn unknown_or_own_foreground_keeps_current() {
        let p = builtin_profiles();
        let r = resolve_profile(&p, None, None, VALORANT_PROFILE_ID, None);
        assert_eq!(r.profile_id, VALORANT_PROFILE_ID);
        let r = resolve_profile(&p, None, Some("Sounder.exe"), VALORANT_PROFILE_ID, Some(r"C:\Apps\sounder.exe"));
        assert_eq!(r.profile_id, VALORANT_PROFILE_ID);
        // A current profile that no longer exists falls back to default.
        let r = resolve_profile(&p, None, None, "pr_deleted", None);
        assert_eq!(r.profile_id, DEFAULT_PROFILE_ID);
    }

    #[test]
    fn find_by_id() {
        let p = builtin_profiles();
        assert!(find(&p, "pr_discord").is_some());
        assert!(find(&p, "nope").is_none());
    }
}
