//! Clip reads and edits: metadata/settings patches, deletion, favorites and play counts.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use rusqlite::{Connection, params};
use sounder_model::{Clip, ClipId, ClipPatch, ClipSettings, Facet, MacroStep, Provenance};

use crate::{Change, DbResultExt, Library, LibraryError, Result, collections, db, facets, hotkeys, ids};

/// Longest clip name kept.
pub(crate) const MAX_NAME_CHARS: usize = 120;
/// Longest transcript kept.
const MAX_TRANSCRIPT_CHARS: usize = 100_000;
/// Longest fade accepted, ms.
const MAX_FADE_MS: u32 = 30_000;
/// Longest emoji string accepted (a grapheme can be several code points).
const MAX_EMOJI_CHARS: usize = 16;

/// Trim, drop control characters, collapse whitespace and bound the length of a display name.
pub(crate) fn clean_name(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NAME_CHARS).collect()
}

/// Normalize a `#rgb` / `#rrggbb` color to lowercase `#rrggbb`.
pub(crate) fn normalize_color(color: &str) -> Option<String> {
    let hex = color.trim().strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        6 => Some(format!("#{}", hex.to_ascii_lowercase())),
        3 => Some(format!("#{}", hex.chars().flat_map(|c| [c, c]).collect::<String>().to_ascii_lowercase())),
        _ => None,
    }
}

/// Normalize an emoji/icon string (empty -> the default icon).
pub(crate) fn normalize_emoji(emoji: &str) -> Option<String> {
    let e = emoji.trim();
    if e.is_empty() {
        return Some(ClipSettings::default().emoji);
    }
    (e.chars().count() <= MAX_EMOJI_CHARS).then(|| e.to_owned())
}

fn finite(v: f32, field: &str) -> Result<f32> {
    if v.is_finite() { Ok(v) } else { Err(LibraryError::Invalid(format!("{field} must be a finite number"))) }
}

/// Validate and clamp clip settings against the source duration.
pub(crate) fn sanitize_settings(settings: &ClipSettings, source_duration_ms: u32) -> Result<ClipSettings> {
    let mut s = settings.clone();
    s.volume_db = finite(s.volume_db, "volume")?.clamp(-24.0, 6.0);
    s.speed = finite(s.speed, "speed")?.clamp(0.5, 2.0);
    s.pitch_st = finite(s.pitch_st, "pitch")?.clamp(-12.0, 12.0);
    if source_duration_ms > 0 && s.start_ms >= source_duration_ms {
        return Err(LibraryError::Invalid("trim start is beyond the end of the clip".into()));
    }
    if let Some(end) = s.end_ms {
        let end = end.min(source_duration_ms.max(1));
        if end <= s.start_ms {
            return Err(LibraryError::Invalid("trim end must be after trim start".into()));
        }
        s.end_ms = if end >= source_duration_ms { None } else { Some(end) };
    }
    s.fade_in_ms = s.fade_in_ms.min(MAX_FADE_MS);
    s.fade_out_ms = s.fade_out_ms.min(MAX_FADE_MS);
    s.color = normalize_color(&s.color)
        .ok_or_else(|| LibraryError::Invalid(format!("invalid color {:?} (expected #rrggbb)", settings.color)))?;
    s.emoji = normalize_emoji(&s.emoji).ok_or_else(|| LibraryError::Invalid("emoji is too long".into()))?;
    Ok(s)
}

/// Sanitize provenance strings (empty source id -> `local`).
pub(crate) fn sanitize_provenance(p: &Provenance) -> Provenance {
    let trim_opt = |s: &Option<String>| s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    let source_id = match p.source_id.trim() {
        "" => "local".to_owned(),
        s => s.to_owned(),
    };
    Provenance {
        source_id,
        source_url: trim_opt(&p.source_url),
        license: p.license,
        attribution: trim_opt(&p.attribution),
        imported_at: p.imported_at,
    }
}

/// Rendered duration of a clip for the given settings.
pub(crate) fn rendered_duration(source_frames: u64, sample_rate: u32, settings: &ClipSettings) -> u32 {
    let frames = usize::try_from(source_frames).unwrap_or(usize::MAX);
    sounder_dsp::render::rendered_duration_ms(frames, sample_rate, settings)
}

fn agent_tags(clip: &Clip) -> &[String] {
    clip.tags.get(&Facet::Agent).map(Vec::as_slice).unwrap_or(&[])
}

/// Whether an edit from `before` to `after` can change deck pages.
fn edit_affects_pages(conn: &Connection, before: &Clip, after: &Clip) -> Result<bool> {
    let visibility_changed = before.content_rating != after.content_rating
        || before.loudness_profile != after.loudness_profile
        || before.misleading != after.misleading;
    let agents_changed = agent_tags(before) != agent_tags(after);
    let reordered = before.name != after.name && (!agent_tags(after).is_empty() || after.is_favorite);
    Ok(visibility_changed || agents_changed || reordered || collections::has_on_deck_smart(conn)?)
}

fn next_favorite_order(conn: &Connection) -> Result<i32> {
    let max: Option<i64> =
        conn.query_row("SELECT MAX(favorite_order) FROM clips WHERE is_favorite = 1", [], |r| r.get(0)).db()?;
    Ok(max.map_or(0, |m| (m + 1).clamp(0, i32::MAX as i64) as i32))
}

fn set_favorite_in(conn: &Connection, id: &str, favorite: bool) -> Result<(Clip, Change)> {
    let mut clip = db::require_clip(conn, id)?;
    if clip.is_favorite == favorite {
        return Ok((clip, Change::default()));
    }
    clip.is_favorite = favorite;
    clip.favorite_order = if favorite { Some(next_favorite_order(conn)?) } else { None };
    conn.execute(
        "UPDATE clips SET is_favorite = ?2, favorite_order = ?3 WHERE id = ?1",
        params![id, favorite as i64, clip.favorite_order.map(i64::from)],
    )
    .db()?;
    let mut change = Change::default();
    change.upsert(id);
    change.pages();
    Ok((clip, change))
}

/// Each facet listed in `patch` replaces the values in `tags` (an empty list clears it); derived
/// facets are ignored.
pub(crate) fn apply_tag_patch(tags: &mut BTreeMap<Facet, Vec<String>>, patch: &BTreeMap<Facet, Vec<String>>) {
    for (facet, values) in patch {
        if facet.is_derived() {
            continue;
        }
        let values = facets::normalize_values(*facet, values);
        if values.is_empty() {
            tags.remove(facet);
        } else {
            tags.insert(*facet, values);
        }
    }
}

/// The `misleading` flag, transcript (an empty one clears it) and tags (see [`apply_tag_patch`])
/// of `patch`, applied to `clip`.
pub(crate) fn apply_metadata(clip: &mut Clip, patch: &ClipPatch) {
    if let Some(m) = patch.misleading {
        clip.misleading = m;
    }
    if let Some(t) = &patch.transcript {
        let t: String = t.trim().chars().take(MAX_TRANSCRIPT_CHARS).collect();
        clip.transcript = (!t.is_empty()).then_some(t);
    }
    if let Some(tags) = &patch.tags {
        apply_tag_patch(&mut clip.tags, tags);
    }
}

/// File name inside `clips/` (defensive against path components in stored names).
pub(crate) fn clip_file(clips_dir: &Path, file_name: &str) -> Option<std::path::PathBuf> {
    let name = Path::new(file_name).file_name()?;
    (name == std::ffi::OsStr::new(file_name)).then(|| clips_dir.join(name))
}

impl Library {
    /// One clip by id (`None` when it does not exist).
    pub fn get_clip(&self, id: &str) -> Result<Option<Clip>> {
        self.read(|conn| db::load_clip(conn, id))
    }

    /// Every clip, oldest first.
    pub fn all_clips(&self) -> Result<Vec<Clip>> {
        self.read(db::load_clips)
    }

    /// Apply a partial update. Settings are validated (trim end after start, finite numbers,
    /// `#rrggbb` color) and clamped to their documented ranges; `duration_ms` is recomputed.
    /// Each facet listed in `patch.tags` replaces the stored values (an empty list clears it);
    /// derived facets are ignored. An empty transcript clears it.
    pub fn update_clip(&self, id: &str, patch: &ClipPatch) -> Result<Clip> {
        self.write(|conn| {
            let before = db::require_clip(conn, id)?;
            let mut clip = before.clone();
            if let Some(name) = &patch.name {
                let name = clean_name(name);
                if name.is_empty() {
                    return Err(LibraryError::Invalid("clip name is empty".into()));
                }
                clip.name = name;
            }
            if let Some(settings) = &patch.settings {
                clip.settings = sanitize_settings(settings, clip.source_duration_ms)?;
            }
            if let Some(r) = patch.content_rating {
                clip.content_rating = r;
            }
            if let Some(l) = patch.loudness_profile {
                clip.loudness_profile = l;
            }
            apply_metadata(&mut clip, patch);
            if let Some(p) = &patch.provenance {
                clip.provenance = Some(sanitize_provenance(p));
            }
            if clip.settings != before.settings {
                let frames = db::source_frames(conn, id)?;
                clip.duration_ms = rendered_duration(frames, clip.source_sample_rate, &clip.settings);
            }
            if clip == before {
                return Ok((clip, Change::default()));
            }
            db::update_clip_row(conn, &clip)?;
            let mut change = Change::default();
            change.upsert(id);
            if clip.settings != before.settings {
                change.invalidate_rendered(id);
            }
            if edit_affects_pages(conn, &before, &clip)? {
                change.pages();
            }
            Ok((clip, change))
        })
    }

    /// Delete clips and their files; also removes them from collections and hotkey macros
    /// (hotkeys left without steps are disabled). Unknown ids are ignored.
    pub fn delete_clips(&self, ids: &[ClipId]) -> Result<()> {
        let clips_dir = self.clips_dir();
        self.write(|conn| {
            let mut seen = HashSet::new();
            let mut doomed: Vec<Clip> = Vec::new();
            for id in ids {
                if seen.insert(id.as_str())
                    && let Some(clip) = db::load_clip(conn, id)?
                {
                    doomed.push(clip);
                }
            }
            let mut change = Change::default();
            if doomed.is_empty() {
                return Ok(((), change));
            }
            let doomed_ids: Vec<ClipId> = doomed.iter().map(|c| c.id.clone()).collect();
            let pages = doomed.iter().any(|c| c.is_favorite || !agent_tags(c).is_empty() || c.last_played_at.is_some())
                || collections::any_on_deck_manual(conn, &doomed_ids)?
                || collections::has_on_deck_smart(conn)?;
            let in_collections: bool = {
                let mut stmt = conn
                    .prepare_cached("SELECT EXISTS (SELECT 1 FROM collection_items WHERE clip_id = ?1)")
                    .db()?;
                let mut any = false;
                for id in &doomed_ids {
                    any |= stmt.query_row([id], |r| r.get::<_, bool>(0)).db()?;
                }
                any
            };
            let before = hotkeys::clip_labels(&hotkeys::load_hotkeys(conn)?);
            {
                let mut delete = conn.prepare_cached("DELETE FROM clips WHERE id = ?1").db()?;
                for id in &doomed_ids {
                    delete.execute([id]).db()?;
                }
            }
            let gone: HashSet<&str> = doomed_ids.iter().map(String::as_str).collect();
            if hotkeys::rewrite(conn, |hk| {
                hk.steps.retain(|s| match s {
                    MacroStep::PlayClip { clip_id } | MacroStep::StopClip { clip_id } => !gone.contains(clip_id.as_str()),
                    _ => true,
                })
            })? {
                change.hotkeys();
                let after = hotkeys::clip_labels(&hotkeys::load_hotkeys(conn)?);
                hotkeys::diff_labels(&before, &after, &mut change);
            }
            for clip in &doomed {
                change.delete(clip.id.clone());
                change.invalidate(clip.id.clone());
                if let Some(path) = clip_file(&clips_dir, &clip.file_name) {
                    change.remove_file(path);
                }
            }
            if pages || in_collections {
                change.pages();
            }
            Ok(((), change))
        })
    }

    /// Mark or unmark a favorite. New favorites are appended to the end of the favorites order.
    pub fn set_favorite(&self, id: &str, favorite: bool) -> Result<Clip> {
        self.write(|conn| set_favorite_in(conn, id, favorite))
    }

    /// Flip the favorite flag (atomically).
    pub fn toggle_favorite(&self, id: &str) -> Result<Clip> {
        self.write(|conn| {
            let current = db::require_clip(conn, id)?;
            set_favorite_in(conn, id, !current.is_favorite)
        })
    }

    /// Set favorite order to the given sequence (ids not listed keep their relative order after).
    /// Ids that are not favorites are ignored.
    pub fn reorder_favorites(&self, ids: &[ClipId]) -> Result<()> {
        self.write(|conn| {
            let mut favorites: Vec<(String, Option<i32>, String)> = {
                let mut stmt = conn
                    .prepare_cached("SELECT id, favorite_order, name FROM clips WHERE is_favorite = 1")
                    .db()?;
                let rows = stmt
                    .query_map([], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, Option<i64>>(1)?.map(|v| v.clamp(i32::MIN as i64, i32::MAX as i64) as i32),
                            r.get::<_, String>(2)?,
                        ))
                    })
                    .db()?;
                rows.collect::<rusqlite::Result<Vec<_>>>().db()?
            };
            favorites.sort_by(|a, b| {
                a.1.unwrap_or(i32::MAX)
                    .cmp(&b.1.unwrap_or(i32::MAX))
                    .then_with(|| a.2.to_lowercase().cmp(&b.2.to_lowercase()))
                    .then_with(|| a.0.cmp(&b.0))
            });
            let mut ordered: Vec<&(String, Option<i32>, String)> = Vec::with_capacity(favorites.len());
            let mut placed = HashSet::new();
            for id in ids {
                if let Some(f) = favorites.iter().find(|f| f.0 == *id)
                    && placed.insert(f.0.as_str())
                {
                    ordered.push(f);
                }
            }
            ordered.extend(favorites.iter().filter(|f| !placed.contains(f.0.as_str())));
            let mut change = Change::default();
            let mut update = conn.prepare_cached("UPDATE clips SET favorite_order = ?2 WHERE id = ?1").db()?;
            for (pos, f) in ordered.iter().enumerate() {
                let pos = pos.min(i32::MAX as usize) as i32;
                if f.1 != Some(pos) {
                    update.execute(params![f.0, pos as i64]).db()?;
                    change.upsert(f.0.clone());
                }
            }
            if change.changed {
                change.pages();
            }
            Ok(((), change))
        })
    }

    /// Increment play count and set `last_played_at` (no version bump).
    pub fn record_play(&self, id: &str) -> Result<()> {
        let n = self.read(|conn| {
            conn.prepare_cached("UPDATE clips SET play_count = play_count + 1, last_played_at = ?2 WHERE id = ?1")
                .db()?
                .execute(params![id, ids::now_ms()])
                .db()
        })?;
        if n == 0 {
            return Err(LibraryError::NotFound(format!("clip {id}")));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_name("  Vine \t Boom\n"), "Vine Boom");
        assert_eq!(clean_name("a\u{0}b"), "a b");
        assert_eq!(clean_name(&"x".repeat(500)).len(), MAX_NAME_CHARS);
    }

    #[test]
    fn colors() {
        assert_eq!(normalize_color("#AABBCC").as_deref(), Some("#aabbcc"));
        assert_eq!(normalize_color(" #fA0 ").as_deref(), Some("#ffaa00"));
        assert_eq!(normalize_color("red"), None);
        assert_eq!(normalize_color("#12345"), None);
        assert_eq!(normalize_color("#gggggg"), None);
    }

    #[test]
    fn settings_validation() {
        let base = ClipSettings::default();
        let s = sanitize_settings(&ClipSettings { volume_db: 40.0, speed: 9.0, pitch_st: -40.0, ..base.clone() }, 5000).unwrap();
        assert_eq!((s.volume_db, s.speed, s.pitch_st), (6.0, 2.0, -12.0));
        assert!(sanitize_settings(&ClipSettings { volume_db: f32::NAN, ..base.clone() }, 5000).is_err());
        assert!(sanitize_settings(&ClipSettings { start_ms: 2000, end_ms: Some(1000), ..base.clone() }, 5000).is_err());
        assert!(sanitize_settings(&ClipSettings { start_ms: 6000, ..base.clone() }, 5000).is_err());
        let s = sanitize_settings(&ClipSettings { start_ms: 100, end_ms: Some(9000), ..base.clone() }, 5000).unwrap();
        assert_eq!(s.end_ms, None, "end beyond the source means end of file");
        let s = sanitize_settings(&ClipSettings { end_ms: Some(4000), emoji: "  ".into(), ..base.clone() }, 5000).unwrap();
        assert_eq!(s.end_ms, Some(4000));
        assert_eq!(s.emoji, "🔊");
        assert!(sanitize_settings(&ClipSettings { color: "blue".into(), ..base }, 5000).is_err());
    }

    #[test]
    fn clip_file_rejects_paths() {
        let dir = Path::new("/lib/clips");
        assert_eq!(clip_file(dir, "c_1.wav"), Some(dir.join("c_1.wav")));
        assert_eq!(clip_file(dir, "../x.wav"), None);
        assert_eq!(clip_file(dir, ""), None);
    }
}
