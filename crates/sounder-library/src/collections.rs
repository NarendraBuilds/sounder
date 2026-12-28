//! Manual and smart collections (PRD FR-4.3, FR-4.6).

use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use sounder_model::{ClipId, ClipQuery, Collection, CollectionId, CollectionKind, MacroStep, Visibility};

use crate::query::{self, MAX_COLLECTION_DEPTH, Snapshot};
use crate::{Change, DbResultExt, Library, LibraryError, Result, db, deck, hotkeys, ids, profiles};

/// Emoji used when a collection is saved without one.
const DEFAULT_EMOJI: &str = "📁";
/// Longest collection name kept.
const MAX_NAME_CHARS: usize = 80;

type CollectionRow = (String, String, String, i32, bool, String, Option<String>);

fn collection_from_row(row: CollectionRow, items: &mut HashMap<String, Vec<String>>) -> Collection {
    let (id, name, emoji, sort, on_deck, kind, query) = row;
    let kind = if kind == "smart" {
        let query: ClipQuery = query
            .as_deref()
            .and_then(|q| match serde_json::from_str(q) {
                Ok(q) => Some(q),
                Err(e) => {
                    tracing::warn!(collection = %id, error = %e, "corrupt smart collection query; using an empty query");
                    None
                }
            })
            .unwrap_or_default();
        CollectionKind::Smart { query }
    } else {
        CollectionKind::Manual { clip_ids: items.remove(&id).unwrap_or_default() }
    };
    Collection { id, name, emoji, sort, on_deck, kind }
}

fn read_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CollectionRow> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get::<_, i64>(3)?.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
        r.get::<_, i64>(4)? != 0,
        r.get(5)?,
        r.get(6)?,
    ))
}

/// Every collection ordered by `sort`, then name.
pub(crate) fn load_collections(conn: &Connection) -> Result<Vec<Collection>> {
    let mut items: HashMap<String, Vec<String>> = HashMap::new();
    {
        let mut stmt = conn
            .prepare_cached("SELECT collection_id, clip_id FROM collection_items ORDER BY collection_id, position")
            .db()?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).db()?;
        for row in rows {
            let (col, clip) = row.db()?;
            items.entry(col).or_default().push(clip);
        }
    }
    let mut stmt = conn
        .prepare_cached(
            "SELECT id, name, emoji, sort, on_deck, kind, query FROM collections \
             ORDER BY sort, name COLLATE NOCASE, id",
        )
        .db()?;
    let rows = stmt.query_map([], read_row).db()?;
    let mut out = Vec::new();
    for row in rows {
        out.push(collection_from_row(row.db()?, &mut items));
    }
    Ok(out)
}

/// One collection by id.
pub(crate) fn load_collection(conn: &Connection, id: &str) -> Result<Option<Collection>> {
    let row = conn
        .query_row("SELECT id, name, emoji, sort, on_deck, kind, query FROM collections WHERE id = ?1", [id], read_row)
        .optional()
        .db()?;
    let Some(row) = row else { return Ok(None) };
    let mut items: HashMap<String, Vec<String>> = HashMap::new();
    if row.5 != "smart" {
        let mut stmt = conn
            .prepare_cached("SELECT clip_id FROM collection_items WHERE collection_id = ?1 ORDER BY position")
            .db()?;
        let ids = stmt.query_map([id], |r| r.get::<_, String>(0)).db()?.collect::<rusqlite::Result<Vec<_>>>().db()?;
        items.insert(id.to_owned(), ids);
    }
    Ok(Some(collection_from_row(row, &mut items)))
}

fn require_collection(conn: &Connection, id: &str) -> Result<Collection> {
    load_collection(conn, id)?.ok_or_else(|| LibraryError::NotFound(format!("collection {id}")))
}

/// Whether a collection with this id exists.
pub(crate) fn collection_exists(conn: &Connection, id: &str) -> Result<bool> {
    conn.prepare_cached("SELECT EXISTS (SELECT 1 FROM collections WHERE id = ?1)")
        .db()?
        .query_row([id], |r| r.get::<_, bool>(0))
        .db()
}

/// Whether any on-deck smart collection exists (clip edits may then change deck pages).
pub(crate) fn has_on_deck_smart(conn: &Connection) -> Result<bool> {
    conn.prepare_cached("SELECT EXISTS (SELECT 1 FROM collections WHERE on_deck = 1 AND kind = 'smart')")
        .db()?
        .query_row([], |r| r.get::<_, bool>(0))
        .db()
}

/// Whether any of `clip_ids` is a member of an on-deck manual collection.
pub(crate) fn any_on_deck_manual(conn: &Connection, clip_ids: &[ClipId]) -> Result<bool> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM collection_items i JOIN collections c ON c.id = i.collection_id \
             WHERE c.on_deck = 1 AND i.clip_id = ?1)",
        )
        .db()?;
    for id in clip_ids {
        if stmt.query_row([id], |r| r.get::<_, bool>(0)).db()? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn write_items(conn: &Connection, id: &str, clip_ids: &[ClipId]) -> Result<()> {
    conn.prepare_cached("DELETE FROM collection_items WHERE collection_id = ?1").db()?.execute([id]).db()?;
    let mut insert = conn
        .prepare_cached("INSERT OR IGNORE INTO collection_items (collection_id, clip_id, position) VALUES (?1, ?2, ?3)")
        .db()?;
    for (pos, clip) in clip_ids.iter().enumerate() {
        insert.execute(params![id, clip, pos as i64]).db()?;
    }
    Ok(())
}

fn store(conn: &Connection, col: &Collection) -> Result<()> {
    let (kind, query) = match &col.kind {
        CollectionKind::Manual { .. } => ("manual", None),
        CollectionKind::Smart { query } => ("smart", Some(db::to_json(query)?)),
    };
    conn.execute(
        "INSERT INTO collections (id, name, emoji, sort, on_deck, kind, query) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, emoji = excluded.emoji, sort = excluded.sort, \
         on_deck = excluded.on_deck, kind = excluded.kind, query = excluded.query",
        params![col.id, col.name, col.emoji, col.sort as i64, col.on_deck as i64, kind, query],
    )
    .db()?;
    match &col.kind {
        CollectionKind::Manual { clip_ids } => write_items(conn, &col.id, clip_ids),
        CollectionKind::Smart { .. } => write_items(conn, &col.id, &[]),
    }
}

/// Clips in an on-deck collection right now.
fn on_deck_set(conn: &Connection) -> Result<HashSet<String>> {
    Ok(query::load_context(conn)?.on_deck)
}

/// Upsert every clip whose on-deck status differs between `before` and `after`.
fn diff_on_deck(before: &HashSet<String>, after: &HashSet<String>, change: &mut Change) {
    let changed: BTreeSet<&String> = before.symmetric_difference(after).collect();
    for id in changed {
        change.upsert(id.clone());
    }
}

/// Ensure following the chain of `collection_id` references from `start` never reaches `self_id`.
fn check_smart_chain(conn: &Connection, self_id: &str, start: &str) -> Result<()> {
    let mut current = start.to_owned();
    for _ in 0..=MAX_COLLECTION_DEPTH {
        if current == self_id {
            return Err(LibraryError::Invalid("a smart collection cannot include itself".into()));
        }
        let Some(col) = load_collection(conn, &current)? else {
            return Ok(());
        };
        match col.kind {
            CollectionKind::Smart { query } => match query.collection_id.filter(|c| !c.is_empty()) {
                Some(next) => current = next,
                None => return Ok(()),
            },
            CollectionKind::Manual { .. } => return Ok(()),
        }
    }
    Err(LibraryError::Invalid(format!("smart collections can be nested at most {MAX_COLLECTION_DEPTH} levels deep")))
}

fn validate(conn: &Connection, collection: &Collection, id: &str) -> Result<Collection> {
    let name: String = collection.name.trim().chars().take(MAX_NAME_CHARS).collect();
    if name.is_empty() {
        return Err(LibraryError::Invalid("collection name is empty".into()));
    }
    let emoji = match collection.emoji.trim() {
        "" => DEFAULT_EMOJI.to_owned(),
        e => e.to_owned(),
    };
    let kind = match &collection.kind {
        CollectionKind::Manual { clip_ids } => {
            let mut seen = HashSet::new();
            let mut ids = Vec::with_capacity(clip_ids.len());
            for clip in clip_ids {
                if !seen.insert(clip.as_str()) {
                    continue;
                }
                if !db::clip_exists(conn, clip)? {
                    return Err(LibraryError::NotFound(format!("clip {clip}")));
                }
                ids.push(clip.clone());
            }
            CollectionKind::Manual { clip_ids: ids }
        }
        CollectionKind::Smart { query } => {
            let mut query = query.clone();
            query.collection_id = query.collection_id.filter(|c| !c.trim().is_empty());
            query.text = query.text.filter(|t| !t.trim().is_empty());
            query.facets.retain(|_, v| !v.is_empty());
            if let Some(target) = &query.collection_id {
                if !collection_exists(conn, target)? {
                    return Err(LibraryError::NotFound(format!("collection {target}")));
                }
                check_smart_chain(conn, id, target)?;
            }
            CollectionKind::Smart { query }
        }
    };
    Ok(Collection { id: id.to_owned(), name, emoji, sort: collection.sort, on_deck: collection.on_deck, kind })
}

/// Remove references to a deleted collection from hotkeys and profiles.
fn cleanup_references(conn: &Connection, id: &str, change: &mut Change) -> Result<()> {
    let page = deck::collection_page_id(id);
    let before = hotkeys::clip_labels(&hotkeys::load_hotkeys(conn)?);
    let changed = hotkeys::rewrite(conn, |hk| {
        hk.steps.retain(|s| match s {
            MacroStep::PlayRandom { collection_id } => collection_id != id,
            MacroStep::SwitchDeckPage { page_id } => *page_id != page,
            _ => true,
        })
    })?;
    if changed {
        change.hotkeys();
        let after = hotkeys::clip_labels(&hotkeys::load_hotkeys(conn)?);
        hotkeys::diff_labels(&before, &after, change);
    }
    if profiles::rewrite(conn, |p| {
        if p.deck_page_id.as_deref() == Some(page.as_str()) {
            p.deck_page_id = None;
        }
    })? {
        change.profiles();
    }
    Ok(())
}

impl Library {
    /// Every collection, ordered by `sort`, then name.
    pub fn collections(&self) -> Result<Vec<Collection>> {
        self.read(load_collections)
    }

    /// Create (empty `id`) or update a collection.
    ///
    /// The name must not be empty; an empty emoji becomes 📁. Manual collections must reference
    /// existing clips (duplicates are dropped); smart collections may reference another existing
    /// collection but never (directly or indirectly) themselves. Unknown non-empty ids fail with
    /// [`LibraryError::NotFound`].
    pub fn save_collection(&self, collection: &Collection) -> Result<Collection> {
        self.write(|conn| {
            let existing = if collection.id.trim().is_empty() {
                None
            } else {
                Some(require_collection(conn, &collection.id)?)
            };
            let id = existing.as_ref().map(|c| c.id.clone()).unwrap_or_else(|| ids::new_id(ids::COLLECTION));
            let col = validate(conn, collection, &id)?;
            if existing.as_ref() == Some(&col) {
                return Ok((col, Change::default()));
            }
            let deck_involved = col.on_deck || existing.as_ref().is_some_and(|c| c.on_deck);
            let before = if deck_involved { Some(on_deck_set(conn)?) } else { None };
            store(conn, &col)?;
            let mut change = Change::default();
            change.pages();
            if let Some(before) = before {
                diff_on_deck(&before, &on_deck_set(conn)?, &mut change);
            }
            let saved = require_collection(conn, &id)?;
            Ok((saved, change))
        })
    }

    /// Delete a collection; hotkey steps and profile deck pages that referenced it are removed.
    pub fn delete_collection(&self, id: &str) -> Result<()> {
        self.write(|conn| {
            let col = require_collection(conn, id)?;
            let before = if col.on_deck { Some(on_deck_set(conn)?) } else { None };
            conn.execute("DELETE FROM collections WHERE id = ?1", [id]).db()?;
            let mut change = Change::default();
            change.pages();
            if let Some(before) = before {
                diff_on_deck(&before, &on_deck_set(conn)?, &mut change);
            }
            cleanup_references(conn, id, &mut change)?;
            Ok(((), change))
        })
    }

    /// Append clips to a manual collection (duplicates ignored).
    pub fn add_to_collection(&self, id: &str, clip_ids: &[ClipId]) -> Result<Collection> {
        self.write(|conn| {
            let col = require_collection(conn, id)?;
            let CollectionKind::Manual { clip_ids: current } = &col.kind else {
                return Err(LibraryError::Invalid("clips can only be added to manual collections".into()));
            };
            let mut next = current.clone();
            for clip in clip_ids {
                if next.contains(clip) {
                    continue;
                }
                if !db::clip_exists(conn, clip)? {
                    return Err(LibraryError::NotFound(format!("clip {clip}")));
                }
                next.push(clip.clone());
            }
            if next.len() == current.len() {
                return Ok((col, Change::default()));
            }
            let before = if col.on_deck { Some(on_deck_set(conn)?) } else { None };
            write_items(conn, id, &next)?;
            let mut change = Change::default();
            change.pages();
            if let Some(before) = before {
                diff_on_deck(&before, &on_deck_set(conn)?, &mut change);
            }
            Ok((require_collection(conn, id)?, change))
        })
    }

    /// Remove clips from a manual collection (ids that are not members are ignored).
    pub fn remove_from_collection(&self, id: &str, clip_ids: &[ClipId]) -> Result<Collection> {
        self.write(|conn| {
            let col = require_collection(conn, id)?;
            let CollectionKind::Manual { clip_ids: current } = &col.kind else {
                return Err(LibraryError::Invalid("clips can only be removed from manual collections".into()));
            };
            let remove: HashSet<&str> = clip_ids.iter().map(String::as_str).collect();
            let next: Vec<ClipId> = current.iter().filter(|c| !remove.contains(c.as_str())).cloned().collect();
            if next.len() == current.len() {
                return Ok((col, Change::default()));
            }
            let before = if col.on_deck { Some(on_deck_set(conn)?) } else { None };
            write_items(conn, id, &next)?;
            let mut change = Change::default();
            change.pages();
            if let Some(before) = before {
                diff_on_deck(&before, &on_deck_set(conn)?, &mut change);
            }
            Ok((require_collection(conn, id)?, change))
        })
    }

    /// Member clip ids in order (smart collections are evaluated with `vis`; clips hidden by
    /// `vis` are left out of manual collections too).
    pub fn collection_clip_ids(&self, id: &CollectionId, vis: &Visibility) -> Result<Vec<ClipId>> {
        let snap = self.read(Snapshot::load)?;
        snap.visible_members(id, vis)
    }
}
