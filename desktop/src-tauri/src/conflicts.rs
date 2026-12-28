//! Hotkey conflict detection (PRD FR-5.4).
//!
//! Pure: compares a candidate hotkey against the other Sounder hotkeys, the built-in shortcuts,
//! the game binds of the relevant profiles, a table of OS / common-app shortcuts, and flags bare
//! typing keys. "The OS refused it" ([`ConflictKind::Unavailable`] from registration) is added by
//! the command layer, which can probe the OS.

use sounder_model::{ConflictKind, GlobalHotkeySettings, Hotkey, HotkeyConflict, Profile, Trigger};

use crate::hotkeys::accel::{Accel, normalize};
use crate::hotkeys::bindings::SystemAction;

/// Canonical shape of a trigger.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Shape {
    /// Shortcut or double tap: one accelerator.
    Single(String),
    /// Leader + key.
    Chord(String, String),
}

impl Shape {
    fn primary(&self) -> &str {
        match self {
            Shape::Single(a) | Shape::Chord(a, _) => a,
        }
    }
}

fn conflict(kind: ConflictKind, message: String, hotkey_id: Option<String>) -> HotkeyConflict {
    HotkeyConflict { kind, message, hotkey_id }
}

/// Parse one accelerator for conflict purposes.
fn parse(raw: &str, mac: bool, out: &mut Vec<HotkeyConflict>) -> Option<String> {
    match Accel::parse(raw, mac) {
        Ok(a) if a.is_modifier_only() => {
            out.push(conflict(
                ConflictKind::Unavailable,
                format!("'{raw}' is a modifier key and can't be used on its own"),
                None,
            ));
            None
        }
        Ok(a) => Some(a.canonical()),
        Err(e) => {
            out.push(conflict(ConflictKind::Unavailable, format!("'{raw}' is not a valid shortcut: {e}"), None));
            None
        }
    }
}

fn shape_of(trigger: &Trigger, mac: bool, out: &mut Vec<HotkeyConflict>) -> Option<Shape> {
    match trigger {
        Trigger::Shortcut { accelerator } | Trigger::DoubleTap { accelerator, .. } => {
            parse(accelerator, mac, out).map(Shape::Single)
        }
        Trigger::Chord { leader, key, .. } => {
            let l = parse(leader, mac, out);
            let k = parse(key, mac, out);
            Some(Shape::Chord(l?, k?))
        }
    }
}

/// Quiet parse for the *other* hotkeys (their problems are not the candidate's conflicts).
fn quiet_shape(trigger: &Trigger, mac: bool) -> Option<Shape> {
    let mut sink = Vec::new();
    shape_of(trigger, mac, &mut sink)
}

fn scopes_overlap(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (None, _) | (_, None) => true,
        (Some(x), Some(y)) => x == y,
    }
}

/// OS and common-app shortcuts (canonical form) with a description.
fn system_shortcuts(mac: bool) -> Vec<(&'static str, &'static str)> {
    let mut list = vec![
        ("Alt+Tab", "Windows: switch apps"),
        ("Alt+Shift+Tab", "Windows: switch apps"),
        ("Alt+F4", "Windows: close window"),
        ("Alt+Escape", "Windows: cycle windows"),
        ("Control+Escape", "Windows: Start menu"),
        ("Control+Alt+Delete", "Windows: security screen"),
        ("Control+Shift+Escape", "Windows: Task Manager"),
        ("Alt+Space", "Windows: window menu"),
        ("Shift+Tab", "Steam overlay"),
        ("F12", "Steam screenshot"),
        ("Alt+Z", "NVIDIA overlay"),
        ("Alt+F1", "NVIDIA screenshot"),
        ("Alt+F9", "NVIDIA recording"),
        ("Alt+F10", "NVIDIA instant replay"),
        ("Alt+R", "NVIDIA / AMD performance overlay"),
        ("Control+Shift+M", "Discord: toggle mute"),
        ("Control+Shift+D", "Discord: toggle deafen"),
        ("Shift+Backquote", "Discord overlay"),
        ("PrintScreen", "Screenshot"),
        ("Alt+PrintScreen", "Screenshot of the active window"),
        ("Shift+PrintScreen", "Screenshot"),
        ("Control+PrintScreen", "Screenshot"),
        ("AudioVolumeUp", "System volume"),
        ("AudioVolumeDown", "System volume"),
        ("AudioVolumeMute", "System volume"),
        ("MediaPlayPause", "Media playback"),
        ("MediaPlay", "Media playback"),
        ("MediaPause", "Media playback"),
        ("MediaStop", "Media playback"),
        ("MediaTrackNext", "Media playback"),
        ("MediaTrackPrevious", "Media playback"),
    ];
    if mac {
        list.extend([
            ("Super+C", "Copy"),
            ("Super+V", "Paste"),
            ("Super+X", "Cut"),
            ("Super+Z", "Undo"),
            ("Super+A", "Select all"),
            ("Super+S", "Save"),
            ("Super+W", "Close tab/window"),
            ("Super+T", "New tab"),
            ("Super+N", "New window"),
            ("Super+F", "Find"),
        ]);
    } else {
        list.extend([
            ("Control+C", "Copy"),
            ("Control+V", "Paste"),
            ("Control+X", "Cut"),
            ("Control+Z", "Undo"),
            ("Control+Y", "Redo"),
            ("Control+A", "Select all"),
            ("Control+S", "Save"),
            ("Control+W", "Close tab/window"),
            ("Control+T", "New tab"),
            ("Control+N", "New window"),
            ("Control+F", "Find"),
        ]);
    }
    if mac {
        list.extend([
            ("Super+Tab", "macOS: switch apps"),
            ("Super+Space", "macOS: Spotlight"),
            ("Super+Q", "macOS: quit app"),
            ("Super+H", "macOS: hide app"),
            ("Super+M", "macOS: minimize"),
        ]);
    }
    list
}

fn system_conflict(accel: &Accel, canonical: &str, mac: bool) -> Option<String> {
    if !mac && accel.sup {
        return Some(format!("'{canonical}' uses the Windows key; Windows reserves most of these shortcuts"));
    }
    system_shortcuts(mac)
        .into_iter()
        .find(|(combo, _)| *combo == canonical)
        .map(|(_, what)| format!("'{canonical}' is a common shortcut ({what})"))
}

/// Keys that type characters (or are essential for typing) when pressed without modifiers.
fn is_typing_key(key: &str) -> bool {
    if key.len() == 1 {
        return key.as_bytes()[0].is_ascii_alphanumeric();
    }
    matches!(
        key,
        "Backquote"
            | "Minus"
            | "Equal"
            | "BracketLeft"
            | "BracketRight"
            | "Backslash"
            | "Semicolon"
            | "Quote"
            | "Comma"
            | "Period"
            | "Slash"
            | "Space"
            | "Enter"
            | "Tab"
            | "Backspace"
    )
}

/// Find every conflict of `hotkey` (the candidate, possibly unsaved) against the current state.
pub fn check_conflicts(
    hotkey: &Hotkey,
    all: &[Hotkey],
    profiles: &[Profile],
    system: &GlobalHotkeySettings,
    mac: bool,
) -> Vec<HotkeyConflict> {
    let mut out = Vec::new();
    let Some(shape) = shape_of(&hotkey.trigger, mac, &mut out) else {
        return out;
    };
    let scope = hotkey.profile_id.as_deref();

    // Other Sounder hotkeys.
    for other in all.iter().filter(|o| o.enabled && (hotkey.id.is_empty() || o.id != hotkey.id)) {
        if !scopes_overlap(scope, other.profile_id.as_deref()) {
            continue;
        }
        let Some(theirs) = quiet_shape(&other.trigger, mac) else { continue };
        let clash = match (&shape, &theirs) {
            (Shape::Single(a), Shape::Single(b)) => a == b,
            (Shape::Single(a), Shape::Chord(l, _)) | (Shape::Chord(l, _), Shape::Single(a)) => a == l,
            (Shape::Chord(l1, k1), Shape::Chord(l2, k2)) => l1 == l2 && k1 == k2,
        };
        if clash {
            out.push(conflict(
                ConflictKind::Sounder,
                format!("Also used by the hotkey '{}'", other.name),
                Some(other.id.clone()),
            ));
        }
    }

    // Built-in shortcuts.
    for action in SystemAction::ALL {
        if let Some(raw) = action.accelerator(system)
            && let Ok(builtin) = normalize(raw, mac)
            && builtin == shape.primary()
        {
            out.push(conflict(
                ConflictKind::Sounder,
                format!("Already used by Sounder's {} shortcut", action.label()),
                None,
            ));
        }
    }

    // Game binds: the hotkey's profile, or every profile for a global hotkey.
    let mut accels: Vec<&str> = vec![shape.primary()];
    if let Shape::Chord(_, key) = &shape {
        accels.push(key);
    }
    for profile in profiles.iter().filter(|p| scope.is_none_or(|s| s == p.id)) {
        for bind in &profile.game_binds {
            let Ok(bound) = normalize(&bind.accelerator, mac) else { continue };
            if accels.contains(&bound.as_str()) {
                out.push(conflict(
                    ConflictKind::GameBind,
                    format!("'{bound}' is bound to '{}' in {} by default", bind.action, profile.name),
                    None,
                ));
            }
        }
    }

    // OS / common app shortcuts and bare typing keys (primary accelerator only: chord keys are
    // registered just for the chord window).
    if let Ok(primary) = Accel::parse(shape.primary(), mac) {
        if let Some(msg) = system_conflict(&primary, shape.primary(), mac) {
            out.push(conflict(ConflictKind::System, msg, None));
        }
        if !primary.has_modifiers() && is_typing_key(&primary.key) {
            out.push(conflict(
                ConflictKind::BareKey,
                format!(
                    "'{}' has no modifier: Sounder will capture it everywhere, so it stops typing in games and chat",
                    primary.key
                ),
                None,
            ));
        }
    }

    let mut seen = std::collections::HashSet::new();
    out.retain(|c| seen.insert((c.kind as u8, c.message.clone(), c.hotkey_id.clone())));
    out
}

/// Canonical OS-registrable accelerators of a trigger that need an OS probe (primary / leader).
pub fn probe_targets(trigger: &Trigger, mac: bool) -> Vec<String> {
    let raw = match trigger {
        Trigger::Shortcut { accelerator } | Trigger::DoubleTap { accelerator, .. } => accelerator,
        Trigger::Chord { leader, .. } => leader,
    };
    match Accel::parse(raw, mac) {
        Ok(a) if a.is_os_registrable() => vec![a.canonical()],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sounder_model::{MacroStep, builtin_profiles};

    fn hk(id: &str, name: &str, profile: Option<&str>, trigger: Trigger) -> Hotkey {
        Hotkey {
            id: id.into(),
            name: name.into(),
            enabled: true,
            profile_id: profile.map(str::to_string),
            trigger,
            steps: vec![MacroStep::PlayClip { clip_id: "c_1".into() }],
        }
    }

    fn sc(a: &str) -> Trigger {
        Trigger::Shortcut { accelerator: a.into() }
    }

    fn chord(l: &str, k: &str) -> Trigger {
        Trigger::Chord { leader: l.into(), key: k.into(), timeout_ms: 800 }
    }

    fn no_system() -> GlobalHotkeySettings {
        GlobalHotkeySettings {
            push_to_talk: None,
            panic: None,
            toggle_fx: None,
            stop_all: None,
            toggle_mic_mute: None,
            ab_compare: None,
            auto_press_game_ptt: None,
        }
    }

    fn kinds(c: &[HotkeyConflict]) -> Vec<ConflictKind> {
        c.iter().map(|c| c.kind).collect()
    }

    #[test]
    fn clean_shortcut_has_no_conflicts() {
        let cand = hk("", "New", None, sc("Control+Alt+Numpad1"));
        let c = check_conflicts(&cand, &[], &builtin_profiles(), &no_system(), false);
        assert!(c.is_empty(), "{c:?}");
    }

    #[test]
    fn sounder_conflicts_respect_scope_enabled_and_identity() {
        let others = vec![
            hk("hk_1", "Airhorn", None, sc("ctrl+alt+1")),
            hk("hk_2", "Bruh", Some("pr_cs2"), sc("Control+Alt+2")),
            {
                let mut h = hk("hk_3", "Disabled", None, sc("Control+Alt+3"));
                h.enabled = false;
                h
            },
        ];
        let p = builtin_profiles();
        let s = no_system();
        let c = check_conflicts(&hk("", "x", Some("pr_valorant"), sc("Control+Alt+1")), &others, &p, &s, false);
        assert_eq!(kinds(&c), vec![ConflictKind::Sounder]);
        assert_eq!(c[0].hotkey_id.as_deref(), Some("hk_1"));
        // Different profiles do not clash.
        let c = check_conflicts(&hk("", "x", Some("pr_valorant"), sc("Control+Alt+2")), &others, &p, &s, false);
        assert!(c.is_empty(), "{c:?}");
        // Global candidate clashes with a profile hotkey.
        let c = check_conflicts(&hk("", "x", None, sc("Control+Alt+2")), &others, &p, &s, false);
        assert_eq!(c.len(), 1);
        // Disabled hotkeys are ignored.
        assert!(check_conflicts(&hk("", "x", None, sc("Control+Alt+3")), &others, &p, &s, false).is_empty());
        // Editing a hotkey does not conflict with itself.
        assert!(check_conflicts(&hk("hk_1", "Airhorn", None, sc("Control+Alt+1")), &others, &p, &s, false).is_empty());
    }

    #[test]
    fn chord_conflicts() {
        let others = vec![hk("hk_c", "Chord", None, chord("Control+K", "1")), hk("hk_s", "Single", None, sc("Control+J"))];
        let p: Vec<Profile> = Vec::new();
        let s = no_system();
        // Shortcut equal to a chord leader.
        let c = check_conflicts(&hk("", "x", None, sc("Control+K")), &others, &p, &s, false);
        assert_eq!(c.iter().filter(|c| c.kind == ConflictKind::Sounder).count(), 1);
        // Same chord.
        let c = check_conflicts(&hk("", "x", None, chord("ctrl+k", "1")), &others, &p, &s, false);
        assert_eq!(c[0].hotkey_id.as_deref(), Some("hk_c"));
        // Same leader, different key: fine.
        assert!(check_conflicts(&hk("", "x", None, chord("Control+K", "2")), &others, &p, &s, false).is_empty());
        // Chord whose leader is another shortcut.
        let c = check_conflicts(&hk("", "x", None, chord("Control+J", "2")), &others, &p, &s, false);
        assert_eq!(c[0].hotkey_id.as_deref(), Some("hk_s"));
    }

    #[test]
    fn builtin_shortcut_conflict() {
        let s = GlobalHotkeySettings::default();
        let c = check_conflicts(&hk("", "x", None, sc("CapsLock")), &[], &[], &s, false);
        assert_eq!(kinds(&c), vec![ConflictKind::Sounder]);
        assert!(c[0].message.contains("push-to-talk"));
        assert!(c[0].hotkey_id.is_none());
    }

    #[test]
    fn game_bind_conflicts() {
        let p = builtin_profiles();
        let s = no_system();
        let c = check_conflicts(&hk("", "x", Some("pr_valorant"), sc("c")), &[], &p, &s, false);
        assert!(c.iter().any(|c| c.kind == ConflictKind::GameBind && c.message.contains("Ability 1")));
        assert!(c.iter().any(|c| c.kind == ConflictKind::BareKey));
        // CS2 binds K to voice; a VALORANT-only hotkey on K is not a CS2 conflict.
        let c = check_conflicts(&hk("", "x", Some("pr_valorant"), sc("K")), &[], &p, &s, false);
        assert!(!c.iter().any(|c| c.kind == ConflictKind::GameBind));
        // A global hotkey is checked against every profile.
        let c = check_conflicts(&hk("", "x", None, sc("K")), &[], &p, &s, false);
        assert!(c.iter().any(|c| c.kind == ConflictKind::GameBind && c.message.contains("Counter-Strike 2")));
        // Chord keys are checked against game binds too.
        let c = check_conflicts(&hk("", "x", Some("pr_valorant"), chord("Control+Alt+K", "4")), &[], &p, &s, false);
        assert!(c.iter().any(|c| c.kind == ConflictKind::GameBind && c.message.contains("Spike")));
    }

    #[test]
    fn system_shortcuts_detected() {
        let s = no_system();
        for a in ["Alt+Tab", "alt+f4", "Ctrl+Shift+Esc", "Win+G", "Shift+`", "Ctrl+C", "PrintScreen", "VolumeUp"] {
            let c = check_conflicts(&hk("", "x", None, sc(a)), &[], &[], &s, false);
            assert!(c.iter().any(|c| c.kind == ConflictKind::System), "{a}: {c:?}");
        }
        let c = check_conflicts(&hk("", "x", None, sc("Super+Q")), &[], &[], &s, true);
        assert!(c.iter().any(|c| c.kind == ConflictKind::System));
        let c = check_conflicts(&hk("", "x", None, sc("Super+K")), &[], &[], &s, true);
        assert!(!c.iter().any(|c| c.kind == ConflictKind::System));
    }

    #[test]
    fn bare_keys() {
        let s = no_system();
        for a in ["K", "1", "Space", "Comma", "Enter"] {
            let c = check_conflicts(&hk("", "x", None, sc(a)), &[], &[], &s, false);
            assert!(c.iter().any(|c| c.kind == ConflictKind::BareKey), "{a}");
        }
        for a in ["Numpad1", "F13", "Shift+K", "Mouse4", "Insert"] {
            let c = check_conflicts(&hk("", "x", None, sc(a)), &[], &[], &s, false);
            assert!(!c.iter().any(|c| c.kind == ConflictKind::BareKey), "{a}");
        }
    }

    #[test]
    fn invalid_or_modifier_only_is_unavailable() {
        let s = no_system();
        let c = check_conflicts(&hk("", "x", None, sc("Ctrl+Foo")), &[], &[], &s, false);
        assert_eq!(kinds(&c), vec![ConflictKind::Unavailable]);
        let c = check_conflicts(&hk("", "x", None, sc("Shift")), &[], &[], &s, false);
        assert_eq!(kinds(&c), vec![ConflictKind::Unavailable]);
        let c = check_conflicts(&hk("", "x", None, chord("Shift", "Foo")), &[], &[], &s, false);
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn probe_targets_skip_mouse_and_use_leader() {
        assert_eq!(probe_targets(&sc("ctrl+alt+1"), false), vec!["Control+Alt+1".to_string()]);
        assert!(probe_targets(&sc("Mouse4"), false).is_empty());
        assert!(probe_targets(&sc("bogus+key"), false).is_empty());
        assert_eq!(probe_targets(&chord("Control+K", "1"), false), vec!["Control+K".to_string()]);
    }
}
