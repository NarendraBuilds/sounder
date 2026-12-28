//! Validation and normalization of a hotkey before it is saved (`save_hotkey`).

use sounder_model::{Hotkey, MacroStep, Trigger};

use super::accel::Accel;
use super::bindings::{CHORD_MAX_MS, CHORD_MIN_MS, DOUBLE_TAP_MAX_MS, DOUBLE_TAP_MIN_MS};
use super::macros::MAX_WAIT_MS;

/// Most steps a macro may have.
pub const MAX_STEPS: usize = 64;

/// Canonicalize one accelerator, rejecting what can never fire.
fn canonical(input: &str, mac: bool) -> Result<String, String> {
    let accel = Accel::parse(input, mac).map_err(|e| {
        let e = e.to_string();
        let mut chars = e.chars();
        chars.next().map_or(e.clone(), |c| c.to_uppercase().chain(chars).collect())
    })?;
    if accel.is_modifier_only() {
        return Err("A shortcut needs a key besides modifiers.".into());
    }
    Ok(accel.canonical())
}

fn trigger_label(trigger: &Trigger) -> String {
    match trigger {
        Trigger::Shortcut { accelerator } => accelerator.clone(),
        Trigger::DoubleTap { accelerator, .. } => format!("{accelerator} ×2"),
        Trigger::Chord { leader, key, .. } => format!("{leader}, {key}"),
    }
}

/// Normalize `hotkey`: canonical accelerators, clamped timings and waits, a non-empty name.
/// Returns a user-facing message when the trigger is unusable.
pub fn normalize_hotkey(mut hotkey: Hotkey, mac: bool) -> Result<Hotkey, String> {
    hotkey.trigger = match hotkey.trigger {
        Trigger::Shortcut { accelerator } => Trigger::Shortcut { accelerator: canonical(&accelerator, mac)? },
        Trigger::DoubleTap { accelerator, window_ms } => Trigger::DoubleTap {
            accelerator: canonical(&accelerator, mac)?,
            window_ms: window_ms.clamp(DOUBLE_TAP_MIN_MS, DOUBLE_TAP_MAX_MS),
        },
        Trigger::Chord { leader, key, timeout_ms } => {
            let leader = canonical(&leader, mac)?;
            let key = canonical(&key, mac)?;
            if leader == key {
                return Err("A chord needs two different keys.".into());
            }
            Trigger::Chord { leader, key, timeout_ms: timeout_ms.clamp(CHORD_MIN_MS, CHORD_MAX_MS) }
        }
    };
    if hotkey.steps.is_empty() {
        return Err("A hotkey needs at least one action.".into());
    }
    if hotkey.steps.len() > MAX_STEPS {
        return Err(format!("A macro can have at most {MAX_STEPS} steps."));
    }
    for step in &mut hotkey.steps {
        match step {
            MacroStep::Wait { ms } => *ms = (*ms).min(MAX_WAIT_MS),
            MacroStep::SetSoundboardVolume { db } | MacroStep::AdjustSoundboardVolume { delta_db: db }
                if !db.is_finite() =>
            {
                return Err("Volume steps need a number of decibels.".into());
            }
            _ => {}
        }
    }
    let name = hotkey.name.trim();
    hotkey.name = if name.is_empty() { trigger_label(&hotkey.trigger) } else { name.to_string() };
    hotkey.profile_id = hotkey.profile_id.filter(|p| !p.trim().is_empty());
    Ok(hotkey)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hk(trigger: Trigger) -> Hotkey {
        Hotkey {
            id: "hk_1".into(),
            name: "  ".into(),
            enabled: true,
            profile_id: Some(String::new()),
            trigger,
            steps: vec![MacroStep::PlayClip { clip_id: "c_1".into() }],
        }
    }

    #[test]
    fn canonicalizes_and_names_from_the_trigger() {
        let out = normalize_hotkey(hk(Trigger::Shortcut { accelerator: "alt + ctrl + 1".into() }), false)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(out.trigger, Trigger::Shortcut { accelerator: "Control+Alt+1".into() });
        assert_eq!(out.name, "Control+Alt+1");
        assert_eq!(out.profile_id, None);
    }

    #[test]
    fn command_or_control_follows_the_platform() {
        let t = Trigger::Shortcut { accelerator: "CommandOrControl+K".into() };
        let mac = normalize_hotkey(hk(t.clone()), true).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(mac.trigger, Trigger::Shortcut { accelerator: "Super+K".into() });
        let win = normalize_hotkey(hk(t), false).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(win.trigger, Trigger::Shortcut { accelerator: "Control+K".into() });
    }

    #[test]
    fn rejects_unusable_triggers() {
        let modifier_only = normalize_hotkey(hk(Trigger::Shortcut { accelerator: "Shift".into() }), false);
        assert!(modifier_only.is_err_and(|e| e.contains("besides modifiers")));
        let unknown = normalize_hotkey(hk(Trigger::Shortcut { accelerator: "Ctrl+Nope".into() }), false);
        assert!(unknown.is_err_and(|e| e.starts_with("Unknown key")));
        let same = Trigger::Chord { leader: "F13".into(), key: "f13".into(), timeout_ms: 1000 };
        assert!(normalize_hotkey(hk(same), false).is_err());
        let mut empty = hk(Trigger::Shortcut { accelerator: "F13".into() });
        empty.steps.clear();
        assert!(normalize_hotkey(empty, false).is_err());
    }

    #[test]
    fn clamps_timings_and_waits() {
        let mut h = hk(Trigger::DoubleTap { accelerator: "F14".into(), window_ms: 5 });
        h.name = " Airhorn ".into();
        h.steps.push(MacroStep::Wait { ms: u32::MAX });
        let out = normalize_hotkey(h, false).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(out.trigger, Trigger::DoubleTap { accelerator: "F14".into(), window_ms: DOUBLE_TAP_MIN_MS });
        assert_eq!(out.steps[1], MacroStep::Wait { ms: MAX_WAIT_MS });
        assert_eq!(out.name, "Airhorn");

        let chord = Trigger::Chord { leader: "ctrl+space".into(), key: "1".into(), timeout_ms: 60_000 };
        let out = normalize_hotkey(hk(chord), false).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(out.trigger, Trigger::Chord { leader: "Control+Space".into(), key: "1".into(), timeout_ms: CHORD_MAX_MS });
        assert_eq!(out.name, "Control+Space, 1");
    }

    #[test]
    fn rejects_non_finite_volumes() {
        let mut h = hk(Trigger::Shortcut { accelerator: "F15".into() });
        h.steps = vec![MacroStep::AdjustSoundboardVolume { delta_db: f32::NAN }];
        assert!(normalize_hotkey(h, false).is_err());
    }
}
