//! Voice presets: read-only built-ins from `sounder_dsp::presets` plus user presets.

use rusqlite::{Connection, OptionalExtension, params};
use sounder_dsp::presets::{BUILTIN_PRESET_IDS, builtin_presets};
use sounder_model::{MacroStep, Preset, PresetId};

use crate::{Change, DbResultExt, Library, LibraryError, Result, db, hotkeys, ids, profiles};

/// Emoji used when a preset is saved without one.
const DEFAULT_EMOJI: &str = "🎙️";
/// Maximum number of effect blocks in a user chain.
const MAX_EFFECTS: usize = 32;
const MAX_NAME_CHARS: usize = 80;
const MAX_DESCRIPTION_CHARS: usize = 500;

fn is_builtin(id: &str) -> bool {
    BUILTIN_PRESET_IDS.contains(&id)
}

/// User presets in creation order. Rows that fail to parse are skipped (and logged).
pub(crate) fn load_user_presets(conn: &Connection) -> Result<Vec<Preset>> {
    let mut stmt = conn.prepare_cached("SELECT id, data FROM presets ORDER BY position, id").db()?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).db()?;
    let mut out = Vec::new();
    for row in rows {
        let (id, data) = row.db()?;
        match serde_json::from_str::<Preset>(&data) {
            Ok(mut p) => {
                p.id = id;
                p.builtin = false;
                out.push(p);
            }
            Err(e) => tracing::warn!(preset = %id, error = %e, "skipping corrupt preset row"),
        }
    }
    Ok(out)
}

fn user_preset_exists(conn: &Connection, id: &str) -> Result<bool> {
    conn.prepare_cached("SELECT EXISTS (SELECT 1 FROM presets WHERE id = ?1)")
        .db()?
        .query_row([id], |r| r.get::<_, bool>(0))
        .db()
}

/// Whether `id` names a built-in or user preset.
pub(crate) fn preset_exists(conn: &Connection, id: &str) -> Result<bool> {
    Ok(is_builtin(id) || user_preset_exists(conn, id)?)
}

fn store(conn: &Connection, preset: &Preset) -> Result<()> {
    let position: Option<i64> =
        conn.query_row("SELECT position FROM presets WHERE id = ?1", [&preset.id], |r| r.get(0)).optional().db()?;
    let position = match position {
        Some(p) => p,
        None => conn.query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM presets", [], |r| r.get(0)).db()?,
    };
    conn.execute(
        "INSERT INTO presets (id, position, data) VALUES (?1, ?2, ?3) \
         ON CONFLICT (id) DO UPDATE SET data = excluded.data",
        params![preset.id, position, db::to_json(preset)?],
    )
    .db()?;
    Ok(())
}

fn validate(preset: &Preset) -> Result<Preset> {
    let mut p = preset.clone();
    p.name = p.name.trim().chars().take(MAX_NAME_CHARS).collect();
    if p.name.is_empty() {
        return Err(LibraryError::Invalid("preset name is empty".into()));
    }
    p.description = p.description.trim().chars().take(MAX_DESCRIPTION_CHARS).collect();
    p.emoji = match p.emoji.trim() {
        "" => DEFAULT_EMOJI.to_owned(),
        e => e.to_owned(),
    };
    if p.chain.effects.len() > MAX_EFFECTS {
        return Err(LibraryError::Invalid(format!("a preset can have at most {MAX_EFFECTS} effects")));
    }
    if !p.chain.wet.is_finite() || !p.chain.output_gain_db.is_finite() {
        return Err(LibraryError::Invalid("preset wet/output gain must be finite numbers".into()));
    }
    p.chain.wet = p.chain.wet.clamp(0.0, 1.0);
    p.chain.output_gain_db = p.chain.output_gain_db.clamp(-24.0, 24.0);
    p.builtin = false;
    Ok(p)
}

impl Library {
    /// Built-in presets (from `sounder_dsp::presets`) followed by user presets.
    pub fn presets(&self) -> Result<Vec<Preset>> {
        let mut all = builtin_presets();
        all.extend(self.read(load_user_presets)?);
        Ok(all)
    }

    /// A built-in or user preset by id.
    pub fn get_preset(&self, id: &str) -> Result<Option<Preset>> {
        Ok(self.presets()?.into_iter().find(|p| p.id == id))
    }

    /// Create (empty `id`) or update a user preset. Built-ins can't be modified: saving one with
    /// `builtin = true` (or a built-in id) creates a copy with a new id.
    pub fn save_preset(&self, preset: &Preset) -> Result<Preset> {
        self.write(|conn| {
            let mut p = validate(preset)?;
            let copy_of_builtin = preset.builtin || is_builtin(&preset.id);
            if copy_of_builtin || p.id.trim().is_empty() {
                if copy_of_builtin
                    && let Some(original) = builtin_presets().into_iter().find(|b| b.id == preset.id)
                    && original.name == p.name
                {
                    p.name = format!("{} (copy)", p.name);
                }
                p.id = ids::new_id(ids::PRESET);
            } else {
                let existing = load_user_presets(conn)?.into_iter().find(|x| x.id == p.id);
                match existing {
                    None => return Err(LibraryError::NotFound(format!("preset {}", p.id))),
                    Some(existing) if existing == p => return Ok((p, Change::default())),
                    Some(_) => {}
                }
            }
            store(conn, &p)?;
            let mut change = Change::default();
            change.presets();
            Ok((p, change))
        })
    }

    /// Delete a user preset (built-ins are read-only). Hotkey `setPreset` steps and profile
    /// presets that referenced it are cleared.
    pub fn delete_preset(&self, id: &PresetId) -> Result<()> {
        self.write(|conn| {
            if is_builtin(id) {
                return Err(LibraryError::Invalid(format!("built-in preset {id} cannot be deleted")));
            }
            let n = conn.execute("DELETE FROM presets WHERE id = ?1", [id]).db()?;
            if n == 0 {
                return Err(LibraryError::NotFound(format!("preset {id}")));
            }
            let mut change = Change::default();
            change.presets();
            let before = hotkeys::clip_labels(&hotkeys::load_hotkeys(conn)?);
            if hotkeys::rewrite(conn, |hk| {
                hk.steps.retain(|s| !matches!(s, MacroStep::SetPreset { preset_id } if preset_id == id))
            })? {
                change.hotkeys();
                let after = hotkeys::clip_labels(&hotkeys::load_hotkeys(conn)?);
                hotkeys::diff_labels(&before, &after, &mut change);
            }
            if profiles::rewrite(conn, |p| {
                if p.preset_id.as_deref() == Some(id.as_str()) {
                    p.preset_id = None;
                }
            })? {
                change.profiles();
            }
            Ok(((), change))
        })
    }
}
