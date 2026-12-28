//! Game profiles: built-ins from `sounder_model::builtin_profiles` (user overrides stored with
//! `builtin = 1`) plus user profiles.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params};
use sounder_model::{GameBind, Profile, ProfileId, builtin_profiles};

use crate::{Change, DbResultExt, Library, LibraryError, Result, db, hotkeys, ids, presets};

const DEFAULT_EMOJI: &str = "🎮";
const MAX_NAME_CHARS: usize = 80;

fn builtin(id: &str) -> Option<Profile> {
    builtin_profiles().into_iter().find(|p| p.id == id)
}

/// Stored rows `(id, builtin, profile)` in position order. Corrupt rows are skipped.
fn load_rows(conn: &Connection) -> Result<Vec<(bool, Profile)>> {
    let mut stmt = conn.prepare_cached("SELECT id, builtin, data FROM profiles ORDER BY position, id").db()?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0, r.get::<_, String>(2)?)))
        .db()?;
    let mut out = Vec::new();
    for row in rows {
        let (id, is_builtin, data) = row.db()?;
        match serde_json::from_str::<Profile>(&data) {
            Ok(mut p) => {
                p.id = id;
                p.builtin = is_builtin;
                out.push((is_builtin, p));
            }
            Err(e) => tracing::warn!(profile = %id, error = %e, "skipping corrupt profile row"),
        }
    }
    Ok(out)
}

/// Built-ins (with overrides applied) followed by user profiles.
pub(crate) fn load_profiles(conn: &Connection) -> Result<Vec<Profile>> {
    let rows = load_rows(conn)?;
    let mut out: Vec<Profile> = builtin_profiles()
        .into_iter()
        .map(|b| {
            rows.iter()
                .find(|(is_builtin, p)| *is_builtin && p.id == b.id)
                .map(|(_, p)| p.clone())
                .unwrap_or(b)
        })
        .collect();
    out.extend(rows.into_iter().filter(|(is_builtin, _)| !is_builtin).map(|(_, p)| p));
    Ok(out)
}

/// Whether `id` names a built-in or user profile.
pub(crate) fn profile_exists(conn: &Connection, id: &str) -> Result<bool> {
    if builtin(id).is_some() {
        return Ok(true);
    }
    conn.prepare_cached("SELECT EXISTS (SELECT 1 FROM profiles WHERE id = ?1 AND builtin = 0)")
        .db()?
        .query_row([id], |r| r.get::<_, bool>(0))
        .db()
}

fn store(conn: &Connection, profile: &Profile) -> Result<()> {
    if profile.builtin && builtin(&profile.id).as_ref() == Some(profile) {
        // Identical to the shipped default: drop the override.
        conn.execute("DELETE FROM profiles WHERE id = ?1", [&profile.id]).db()?;
        return Ok(());
    }
    let position: Option<i64> =
        conn.query_row("SELECT position FROM profiles WHERE id = ?1", [&profile.id], |r| r.get(0)).optional().db()?;
    let position = match position {
        Some(p) => p,
        None => conn.query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM profiles", [], |r| r.get(0)).db()?,
    };
    conn.execute(
        "INSERT INTO profiles (id, builtin, position, data) VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT (id) DO UPDATE SET builtin = excluded.builtin, data = excluded.data",
        params![profile.id, profile.builtin as i64, position, db::to_json(profile)?],
    )
    .db()?;
    Ok(())
}

/// Apply `edit` to every profile (built-ins included); persists and returns `true` if any changed.
pub(crate) fn rewrite(conn: &Connection, mut edit: impl FnMut(&mut Profile)) -> Result<bool> {
    let mut any = false;
    for mut p in load_profiles(conn)? {
        let before = p.clone();
        edit(&mut p);
        if p != before {
            store(conn, &p)?;
            any = true;
        }
    }
    Ok(any)
}

fn validate(conn: &Connection, profile: &Profile) -> Result<Profile> {
    let mut p = profile.clone();
    p.name = p.name.trim().chars().take(MAX_NAME_CHARS).collect();
    if p.name.is_empty() {
        return Err(LibraryError::Invalid("profile name is empty".into()));
    }
    p.emoji = match p.emoji.trim() {
        "" => DEFAULT_EMOJI.to_owned(),
        e => e.to_owned(),
    };
    let mut seen = HashSet::new();
    p.exe_names = profile
        .exe_names
        .iter()
        .map(|e| e.trim().to_owned())
        .filter(|e| !e.is_empty() && seen.insert(e.to_lowercase()))
        .collect();
    p.preset_id = p.preset_id.filter(|id| !id.trim().is_empty());
    if let Some(preset) = &p.preset_id
        && !presets::preset_exists(conn, preset)?
    {
        return Err(LibraryError::Invalid(format!("unknown preset {preset}")));
    }
    p.deck_page_id = p.deck_page_id.map(|d| d.trim().to_owned()).filter(|d| !d.is_empty());
    p.game_binds = profile
        .game_binds
        .iter()
        .filter(|b| !b.accelerator.trim().is_empty())
        .map(|b| GameBind { accelerator: b.accelerator.trim().to_owned(), action: b.action.trim().to_owned() })
        .collect();
    p.setup_hint = p.setup_hint.filter(|h| !h.trim().is_empty());
    Ok(p)
}

impl Library {
    /// Built-in profiles (from `sounder_model::builtin_profiles`, with user overrides applied)
    /// followed by user profiles.
    pub fn profiles(&self) -> Result<Vec<Profile>> {
        self.read(load_profiles)
    }

    /// Create (empty `id`) or update a profile. Saving a built-in id stores an override of that
    /// built-in (it stays a built-in); unknown non-empty ids fail with [`LibraryError::NotFound`].
    pub fn save_profile(&self, profile: &Profile) -> Result<Profile> {
        self.write(|conn| {
            let mut p = validate(conn, profile)?;
            if builtin(&p.id).is_some() {
                p.builtin = true;
            } else if p.id.trim().is_empty() {
                p.id = ids::new_id(ids::PROFILE);
                p.builtin = false;
            } else if profile_exists(conn, &p.id)? {
                p.builtin = false;
            } else {
                return Err(LibraryError::NotFound(format!("profile {}", p.id)));
            }
            if load_profiles(conn)?.contains(&p) {
                return Ok((p, Change::default()));
            }
            store(conn, &p)?;
            let mut change = Change::default();
            change.profiles();
            Ok((p, change))
        })
    }

    /// User profiles only; built-ins can't be deleted. Hotkeys scoped to the deleted profile
    /// are disabled and become unscoped.
    pub fn delete_profile(&self, id: &ProfileId) -> Result<()> {
        self.write(|conn| {
            if builtin(id).is_some() {
                return Err(LibraryError::Invalid(format!("built-in profile {id} cannot be deleted")));
            }
            let n = conn.execute("DELETE FROM profiles WHERE id = ?1 AND builtin = 0", [id]).db()?;
            if n == 0 {
                return Err(LibraryError::NotFound(format!("profile {id}")));
            }
            let mut change = Change::default();
            change.profiles();
            let before = hotkeys::clip_labels(&hotkeys::load_hotkeys(conn)?);
            if hotkeys::rewrite(conn, |hk| {
                if hk.profile_id.as_deref() == Some(id.as_str()) {
                    hk.profile_id = None;
                    hk.enabled = false;
                }
            })? {
                change.hotkeys();
                let after = hotkeys::clip_labels(&hotkeys::load_hotkeys(conn)?);
                hotkeys::diff_labels(&before, &after, &mut change);
            }
            Ok(((), change))
        })
    }
}
