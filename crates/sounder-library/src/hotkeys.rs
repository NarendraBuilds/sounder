//! Hotkeys and macros (PRD §6.5): storage, validation and clip-reference helpers.

use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use sounder_model::{Hotkey, HotkeyId, MacroStep, Trigger};

use crate::{Change, DbResultExt, Library, LibraryError, Result, collections, db, ids, presets, profiles};

/// Maximum number of macro steps per hotkey.
const MAX_STEPS: usize = 64;

/// All hotkeys in creation order. Rows that fail to parse are skipped (and logged).
pub(crate) fn load_hotkeys(conn: &Connection) -> Result<Vec<Hotkey>> {
    let mut stmt = conn.prepare_cached("SELECT id, data FROM hotkeys ORDER BY position, id").db()?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).db()?;
    let mut out = Vec::new();
    for row in rows {
        let (id, data) = row.db()?;
        match serde_json::from_str::<Hotkey>(&data) {
            Ok(mut hk) => {
                hk.id = id;
                out.push(hk);
            }
            Err(e) => tracing::warn!(hotkey = %id, error = %e, "skipping corrupt hotkey row"),
        }
    }
    Ok(out)
}

fn position_of(conn: &Connection, id: &str) -> Result<Option<i64>> {
    conn.query_row("SELECT position FROM hotkeys WHERE id = ?1", [id], |r| r.get(0)).optional().db()
}

fn store(conn: &Connection, hotkey: &Hotkey) -> Result<()> {
    let position = match position_of(conn, &hotkey.id)? {
        Some(p) => p,
        None => conn.query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM hotkeys", [], |r| r.get(0)).db()?,
    };
    conn.execute(
        "INSERT INTO hotkeys (id, position, data) VALUES (?1, ?2, ?3) \
         ON CONFLICT (id) DO UPDATE SET data = excluded.data",
        params![hotkey.id, position, db::to_json(hotkey)?],
    )
    .db()?;
    Ok(())
}

/// Display label of a trigger, e.g. `Ctrl+Alt+1`, `F8 ×2`, `Ctrl+K, 1`.
pub(crate) fn trigger_label(trigger: &Trigger) -> String {
    match trigger {
        Trigger::Shortcut { accelerator } => accelerator.clone(),
        Trigger::DoubleTap { accelerator, .. } => format!("{accelerator} ×2"),
        Trigger::Chord { leader, key, .. } => format!("{leader}, {key}"),
    }
}

/// Label of the first enabled hotkey that plays each clip.
pub(crate) fn clip_labels(hotkeys: &[Hotkey]) -> HashMap<String, String> {
    let mut labels = HashMap::new();
    for hk in hotkeys.iter().filter(|h| h.enabled) {
        for step in &hk.steps {
            if let MacroStep::PlayClip { clip_id } = step {
                labels.entry(clip_id.clone()).or_insert_with(|| trigger_label(&hk.trigger));
            }
        }
    }
    labels
}

/// Clips played by at least one enabled hotkey.
pub(crate) fn clips_with_hotkeys(hotkeys: &[Hotkey]) -> HashSet<String> {
    clip_labels(hotkeys).into_keys().collect()
}

/// Record in `change` every clip whose hotkey label changed between `before` and `after`.
pub(crate) fn diff_labels(before: &HashMap<String, String>, after: &HashMap<String, String>, change: &mut Change) {
    let ids: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    for id in ids {
        if before.get(id) != after.get(id) {
            change.upsert(id.clone());
        }
    }
}

/// Apply `edit` to every hotkey; persists and returns `true` if any hotkey changed. Hotkeys left
/// without steps are disabled.
pub(crate) fn rewrite(conn: &Connection, mut edit: impl FnMut(&mut Hotkey)) -> Result<bool> {
    let mut any = false;
    for mut hk in load_hotkeys(conn)? {
        let before = hk.clone();
        edit(&mut hk);
        if hk.steps.is_empty() && !before.steps.is_empty() {
            hk.enabled = false;
        }
        if hk != before {
            store(conn, &hk)?;
            any = true;
        }
    }
    Ok(any)
}

fn finite_clamp(v: f32, lo: f32, hi: f32, field: &str) -> Result<f32> {
    if !v.is_finite() {
        return Err(LibraryError::Invalid(format!("{field} must be a finite number")));
    }
    Ok(v.clamp(lo, hi))
}

fn validate(conn: &Connection, hotkey: &Hotkey) -> Result<Hotkey> {
    let mut hk = hotkey.clone();
    let blank = |s: &str| s.trim().is_empty();
    hk.trigger = match &hk.trigger {
        Trigger::Shortcut { accelerator } => {
            if blank(accelerator) {
                return Err(LibraryError::Invalid("hotkey accelerator is empty".into()));
            }
            Trigger::Shortcut { accelerator: accelerator.trim().to_owned() }
        }
        Trigger::DoubleTap { accelerator, window_ms } => {
            if blank(accelerator) {
                return Err(LibraryError::Invalid("hotkey accelerator is empty".into()));
            }
            Trigger::DoubleTap { accelerator: accelerator.trim().to_owned(), window_ms: (*window_ms).clamp(100, 2_000) }
        }
        Trigger::Chord { leader, key, timeout_ms } => {
            if blank(leader) || blank(key) {
                return Err(LibraryError::Invalid("chord leader and key must both be set".into()));
            }
            Trigger::Chord {
                leader: leader.trim().to_owned(),
                key: key.trim().to_owned(),
                timeout_ms: (*timeout_ms).clamp(200, 10_000),
            }
        }
    };
    if hk.steps.len() > MAX_STEPS {
        return Err(LibraryError::Invalid(format!("a macro can have at most {MAX_STEPS} steps")));
    }
    for step in &mut hk.steps {
        match step {
            MacroStep::PlayClip { clip_id } | MacroStep::StopClip { clip_id } => {
                if !db::clip_exists(conn, clip_id)? {
                    return Err(LibraryError::Invalid(format!("macro references unknown clip {clip_id}")));
                }
            }
            MacroStep::PlayRandom { collection_id } => {
                if !collections::collection_exists(conn, collection_id)? {
                    return Err(LibraryError::Invalid(format!("macro references unknown collection {collection_id}")));
                }
            }
            MacroStep::SetPreset { preset_id } => {
                if !presets::preset_exists(conn, preset_id)? {
                    return Err(LibraryError::Invalid(format!("macro references unknown preset {preset_id}")));
                }
            }
            MacroStep::SetSoundboardVolume { db } => *db = finite_clamp(*db, -60.0, 12.0, "volume")?,
            MacroStep::AdjustSoundboardVolume { delta_db } => *delta_db = finite_clamp(*delta_db, -24.0, 24.0, "volume step")?,
            MacroStep::Wait { ms } => *ms = (*ms).min(60_000),
            MacroStep::SwitchDeckPage { page_id } => {
                if blank(page_id) {
                    return Err(LibraryError::Invalid("deck page id is empty".into()));
                }
            }
            MacroStep::StopAll | MacroStep::ToggleFx | MacroStep::SetFx { .. } | MacroStep::ToggleMicMute => {}
        }
    }
    if let Some(profile_id) = &hk.profile_id
        && !profiles::profile_exists(conn, profile_id)?
    {
        return Err(LibraryError::Invalid(format!("unknown profile {profile_id}")));
    }
    hk.name = hk.name.trim().to_owned();
    if hk.name.is_empty() {
        hk.name = trigger_label(&hk.trigger);
    }
    Ok(hk)
}

impl Library {
    /// Every hotkey, in creation order.
    pub fn hotkeys(&self) -> Result<Vec<Hotkey>> {
        self.read(load_hotkeys)
    }

    /// Create (empty `id`) or update a hotkey. Accelerators must be set; clips, collections,
    /// presets and the profile referenced by the hotkey must exist.
    pub fn save_hotkey(&self, hotkey: &Hotkey) -> Result<Hotkey> {
        self.write(|conn| {
            let mut hk = validate(conn, hotkey)?;
            if hk.id.trim().is_empty() {
                hk.id = ids::new_id(ids::HOTKEY);
            } else if position_of(conn, &hk.id)?.is_none() {
                return Err(LibraryError::NotFound(format!("hotkey {}", hk.id)));
            }
            let all = load_hotkeys(conn)?;
            if all.iter().any(|h| h.id == hk.id && *h == hk) {
                return Ok((hk, Change::default()));
            }
            let before = clip_labels(&all);
            store(conn, &hk)?;
            let after = clip_labels(&load_hotkeys(conn)?);
            let mut change = Change::default();
            change.hotkeys();
            diff_labels(&before, &after, &mut change);
            Ok((hk, change))
        })
    }

    /// Delete a hotkey.
    pub fn delete_hotkey(&self, id: &HotkeyId) -> Result<()> {
        self.write(|conn| {
            let before = clip_labels(&load_hotkeys(conn)?);
            let n = conn.execute("DELETE FROM hotkeys WHERE id = ?1", [id]).db()?;
            if n == 0 {
                return Err(LibraryError::NotFound(format!("hotkey {id}")));
            }
            let after = clip_labels(&load_hotkeys(conn)?);
            let mut change = Change::default();
            change.hotkeys();
            diff_labels(&before, &after, &mut change);
            Ok(((), change))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hk(id: &str, enabled: bool, trigger: Trigger, clips: &[&str]) -> Hotkey {
        Hotkey {
            id: id.into(),
            name: id.into(),
            enabled,
            profile_id: None,
            trigger,
            steps: clips.iter().map(|c| MacroStep::PlayClip { clip_id: (*c).into() }).collect(),
        }
    }

    #[test]
    fn labels() {
        assert_eq!(trigger_label(&Trigger::Shortcut { accelerator: "Ctrl+1".into() }), "Ctrl+1");
        assert_eq!(trigger_label(&Trigger::DoubleTap { accelerator: "F8".into(), window_ms: 300 }), "F8 ×2");
        assert_eq!(
            trigger_label(&Trigger::Chord { leader: "Ctrl+K".into(), key: "1".into(), timeout_ms: 1000 }),
            "Ctrl+K, 1"
        );
    }

    #[test]
    fn first_enabled_hotkey_wins() {
        let list = vec![
            hk("a", false, Trigger::Shortcut { accelerator: "F1".into() }, &["c1"]),
            hk("b", true, Trigger::Shortcut { accelerator: "F2".into() }, &["c1", "c2"]),
            hk("c", true, Trigger::Shortcut { accelerator: "F3".into() }, &["c1", "c3"]),
        ];
        let labels = clip_labels(&list);
        assert_eq!(labels["c1"], "F2");
        assert_eq!(labels["c2"], "F2");
        assert_eq!(labels["c3"], "F3");
        assert_eq!(clips_with_hotkeys(&list).len(), 3);
    }

    #[test]
    fn label_diff() {
        let before = HashMap::from([("a".to_string(), "F1".to_string()), ("b".to_string(), "F2".to_string())]);
        let after = HashMap::from([("a".to_string(), "F1".to_string()), ("c".to_string(), "F3".to_string())]);
        let mut change = Change::default();
        diff_labels(&before, &after, &mut change);
        let n = change.into_notice(1);
        assert_eq!(n.upserted, vec!["b".to_string(), "c".to_string()]);
    }
}
