//! SQLite schema, migrations and clip row mapping.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sounder_model::{Clip, ClipSettings, Facet, Provenance};

use crate::{DbResultExt, LibraryError, Result};

/// `meta` key holding the library version.
pub(crate) const META_LIBRARY_VERSION: &str = "library_version";
/// `meta` key prefix for installed starter-pack sounds (`starter_pack:<key>` -> clip id).
pub(crate) const META_STARTER_PREFIX: &str = "starter_pack:";

/// Ordered migrations; `PRAGMA user_version` stores how many have been applied.
const MIGRATIONS: &[&str] = &[
    // v1: initial schema.
    r#"
    CREATE TABLE meta (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    INSERT INTO meta (key, value) VALUES ('library_version', '0');

    CREATE TABLE clips (
        id                 TEXT PRIMARY KEY,
        name               TEXT NOT NULL,
        file_name          TEXT NOT NULL,
        source_duration_ms INTEGER NOT NULL,
        duration_ms        INTEGER NOT NULL,
        source_sample_rate INTEGER NOT NULL,
        source_channels    INTEGER NOT NULL,
        source_frames      INTEGER NOT NULL,
        lufs               REAL,
        peak_dbtp          REAL,
        norm_gain_db       REAL NOT NULL DEFAULT 0,
        created_at         INTEGER NOT NULL,
        play_count         INTEGER NOT NULL DEFAULT 0,
        last_played_at     INTEGER,
        is_favorite        INTEGER NOT NULL DEFAULT 0,
        favorite_order     INTEGER,
        content_rating     TEXT NOT NULL DEFAULT 'clean',
        loudness_profile   TEXT NOT NULL DEFAULT 'normal',
        misleading         INTEGER NOT NULL DEFAULT 0,
        transcript         TEXT,
        provenance         TEXT,
        settings           TEXT NOT NULL,
        content_hash       TEXT NOT NULL DEFAULT ''
    );
    CREATE INDEX clips_content_hash ON clips (content_hash);
    CREATE INDEX clips_favorite ON clips (is_favorite, favorite_order);

    CREATE TABLE clip_tags (
        clip_id  TEXT NOT NULL REFERENCES clips (id) ON DELETE CASCADE,
        facet    TEXT NOT NULL,
        value    TEXT NOT NULL,
        position INTEGER NOT NULL,
        PRIMARY KEY (clip_id, facet, value)
    );
    CREATE INDEX clip_tags_facet_value ON clip_tags (facet, value);

    CREATE TABLE collections (
        id      TEXT PRIMARY KEY,
        name    TEXT NOT NULL,
        emoji   TEXT NOT NULL,
        sort    INTEGER NOT NULL DEFAULT 0,
        on_deck INTEGER NOT NULL DEFAULT 0,
        kind    TEXT NOT NULL CHECK (kind IN ('manual', 'smart')),
        query   TEXT
    );

    CREATE TABLE collection_items (
        collection_id TEXT NOT NULL REFERENCES collections (id) ON DELETE CASCADE,
        clip_id       TEXT NOT NULL REFERENCES clips (id) ON DELETE CASCADE,
        position      INTEGER NOT NULL,
        PRIMARY KEY (collection_id, clip_id)
    );
    CREATE INDEX collection_items_clip ON collection_items (clip_id);

    CREATE TABLE presets (
        id       TEXT PRIMARY KEY,
        position INTEGER NOT NULL,
        data     TEXT NOT NULL
    );

    CREATE TABLE hotkeys (
        id       TEXT PRIMARY KEY,
        position INTEGER NOT NULL,
        data     TEXT NOT NULL
    );

    CREATE TABLE profiles (
        id       TEXT PRIMARY KEY,
        builtin  INTEGER NOT NULL,
        position INTEGER NOT NULL,
        data     TEXT NOT NULL
    );

    CREATE TABLE paired_devices (
        id           TEXT PRIMARY KEY,
        name         TEXT NOT NULL,
        platform     TEXT NOT NULL,
        token_sha256 BLOB NOT NULL,
        paired_at    INTEGER NOT NULL,
        last_seen_at INTEGER
    );
    "#,
];

/// Number of the newest schema this build understands.
pub(crate) fn schema_version() -> i64 {
    MIGRATIONS.len() as i64
}

/// Open the database file, configure the connection and run pending migrations.
pub(crate) fn open(path: &Path) -> Result<Connection> {
    let mut conn = Connection::open(path).db()?;
    conn.busy_timeout(Duration::from_secs(5)).db()?;
    let mode: String = conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0)).db()?;
    if !mode.eq_ignore_ascii_case("wal") {
        tracing::warn!(%mode, "SQLite did not switch to WAL journal mode");
    }
    conn.pragma_update(None, "foreign_keys", true).db()?;
    conn.pragma_update(None, "synchronous", "NORMAL").db()?;
    migrate(&mut conn)?;
    Ok(conn)
}

/// Apply every migration newer than `PRAGMA user_version`. Idempotent.
pub(crate) fn migrate(conn: &mut Connection) -> Result<()> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).db()?;
    let latest = schema_version();
    if current > latest {
        return Err(LibraryError::Db(format!(
            "library schema version {current} is newer than this build supports ({latest}); update Sounder"
        )));
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current.max(0) as usize) {
        let tx = conn.transaction().db()?;
        tx.execute_batch(sql).db()?;
        tx.pragma_update(None, "user_version", index as i64 + 1).db()?;
        tx.commit().db()?;
        tracing::info!(version = index + 1, "migrated library schema");
    }
    Ok(())
}

pub(crate) fn get_meta(conn: &Connection, key: &str) -> Result<Option<String>> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional().db()
}

pub(crate) fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .db()?;
    Ok(())
}

// ---------- enum/JSON helpers ----------

/// Serialize a unit enum to its serde string (`ContentRating::Explicit` -> `"explicit"`).
pub(crate) fn enum_str<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(s)) => s,
        _ => String::new(),
    }
}

/// Parse a unit enum from its serde string, falling back to the default for unknown values.
pub(crate) fn enum_parse<T: DeserializeOwned + Default>(s: &str) -> T {
    serde_json::from_value(serde_json::Value::String(s.to_owned())).unwrap_or_default()
}

pub(crate) fn to_json<T: Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|e| LibraryError::Invalid(format!("could not serialize: {e}")))
}

pub(crate) fn clamp_u32(v: i64) -> u32 {
    v.clamp(0, u32::MAX as i64) as u32
}

// ---------- clips ----------

const CLIP_COLUMNS: &str = "id, name, file_name, source_duration_ms, duration_ms, source_sample_rate, \
     source_channels, lufs, peak_dbtp, norm_gain_db, created_at, play_count, last_played_at, \
     is_favorite, favorite_order, content_rating, loudness_profile, misleading, transcript, \
     provenance, settings";

fn clip_from_row(row: &Row<'_>) -> rusqlite::Result<Clip> {
    let id: String = row.get(0)?;
    let settings_json: String = row.get(20)?;
    let settings: ClipSettings = serde_json::from_str(&settings_json).unwrap_or_else(|e| {
        tracing::warn!(clip = %id, error = %e, "corrupt clip settings; using defaults");
        ClipSettings::default()
    });
    let provenance: Option<Provenance> = row
        .get::<_, Option<String>>(19)?
        .and_then(|json| serde_json::from_str(&json).ok());
    let content_rating: String = row.get(15)?;
    let loudness_profile: String = row.get(16)?;
    Ok(Clip {
        name: row.get(1)?,
        file_name: row.get(2)?,
        source_duration_ms: clamp_u32(row.get(3)?),
        duration_ms: clamp_u32(row.get(4)?),
        source_sample_rate: clamp_u32(row.get(5)?),
        source_channels: row.get::<_, i64>(6)?.clamp(0, u16::MAX as i64) as u16,
        lufs: row.get::<_, Option<f64>>(7)?.map(|v| v as f32),
        peak_dbtp: row.get::<_, Option<f64>>(8)?.map(|v| v as f32),
        norm_gain_db: row.get::<_, f64>(9)? as f32,
        created_at: row.get(10)?,
        play_count: clamp_u32(row.get(11)?),
        last_played_at: row.get(12)?,
        is_favorite: row.get::<_, i64>(13)? != 0,
        favorite_order: row.get::<_, Option<i64>>(14)?.map(|v| v.clamp(i32::MIN as i64, i32::MAX as i64) as i32),
        content_rating: enum_parse(&content_rating),
        loudness_profile: enum_parse(&loudness_profile),
        misleading: row.get::<_, i64>(17)? != 0,
        transcript: row.get(18)?,
        tags: BTreeMap::new(),
        provenance,
        settings,
        id,
    })
}

fn tags_for(conn: &Connection, id: &str) -> Result<BTreeMap<Facet, Vec<String>>> {
    let mut stmt = conn
        .prepare_cached("SELECT facet, value FROM clip_tags WHERE clip_id = ?1 ORDER BY facet, position")
        .db()?;
    let rows = stmt.query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).db()?;
    let mut tags: BTreeMap<Facet, Vec<String>> = BTreeMap::new();
    for row in rows {
        let (facet, value) = row.db()?;
        if let Some(facet) = Facet::from_key(&facet) {
            tags.entry(facet).or_default().push(value);
        }
    }
    Ok(tags)
}

/// Load one clip with its tags.
pub(crate) fn load_clip(conn: &Connection, id: &str) -> Result<Option<Clip>> {
    let sql = format!("SELECT {CLIP_COLUMNS} FROM clips WHERE id = ?1");
    let clip = conn.prepare_cached(&sql).db()?.query_row([id], clip_from_row).optional().db()?;
    match clip {
        Some(mut clip) => {
            clip.tags = tags_for(conn, id)?;
            Ok(Some(clip))
        }
        None => Ok(None),
    }
}

/// Load one clip or fail with [`LibraryError::NotFound`].
pub(crate) fn require_clip(conn: &Connection, id: &str) -> Result<Clip> {
    load_clip(conn, id)?.ok_or_else(|| LibraryError::NotFound(format!("clip {id}")))
}

/// Load every clip with its tags, ordered by creation time.
pub(crate) fn load_clips(conn: &Connection) -> Result<Vec<Clip>> {
    let mut tags: HashMap<String, BTreeMap<Facet, Vec<String>>> = HashMap::new();
    {
        let mut stmt = conn
            .prepare_cached("SELECT clip_id, facet, value FROM clip_tags ORDER BY clip_id, facet, position")
            .db()?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))
            .db()?;
        for row in rows {
            let (clip_id, facet, value) = row.db()?;
            if let Some(facet) = Facet::from_key(&facet) {
                tags.entry(clip_id).or_default().entry(facet).or_default().push(value);
            }
        }
    }
    let sql = format!("SELECT {CLIP_COLUMNS} FROM clips ORDER BY created_at, id");
    let mut stmt = conn.prepare_cached(&sql).db()?;
    let rows = stmt.query_map([], clip_from_row).db()?;
    let mut clips = Vec::new();
    for row in rows {
        let mut clip = row.db()?;
        if let Some(t) = tags.remove(&clip.id) {
            clip.tags = t;
        }
        clips.push(clip);
    }
    Ok(clips)
}

/// Insert a new clip row plus its tags.
pub(crate) fn insert_clip(conn: &Connection, clip: &Clip, source_frames: u64, content_hash: &str) -> Result<()> {
    let provenance = clip.provenance.as_ref().map(to_json).transpose()?;
    conn.execute(
        "INSERT INTO clips (id, name, file_name, source_duration_ms, duration_ms, source_sample_rate, \
         source_channels, source_frames, lufs, peak_dbtp, norm_gain_db, created_at, play_count, \
         last_played_at, is_favorite, favorite_order, content_rating, loudness_profile, misleading, \
         transcript, provenance, settings, content_hash) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, \
         ?20, ?21, ?22, ?23)",
        params![
            clip.id,
            clip.name,
            clip.file_name,
            clip.source_duration_ms as i64,
            clip.duration_ms as i64,
            clip.source_sample_rate as i64,
            clip.source_channels as i64,
            source_frames.min(i64::MAX as u64) as i64,
            clip.lufs.map(f64::from),
            clip.peak_dbtp.map(f64::from),
            clip.norm_gain_db as f64,
            clip.created_at,
            clip.play_count as i64,
            clip.last_played_at,
            clip.is_favorite as i64,
            clip.favorite_order.map(i64::from),
            enum_str(&clip.content_rating),
            enum_str(&clip.loudness_profile),
            clip.misleading as i64,
            clip.transcript,
            provenance,
            to_json(&clip.settings)?,
            content_hash,
        ],
    )
    .db()?;
    replace_tags(conn, &clip.id, &clip.tags)?;
    Ok(())
}

/// Persist every user-editable column of an existing clip (and its tags).
pub(crate) fn update_clip_row(conn: &Connection, clip: &Clip) -> Result<()> {
    let provenance = clip.provenance.as_ref().map(to_json).transpose()?;
    conn.execute(
        "UPDATE clips SET name = ?2, duration_ms = ?3, norm_gain_db = ?4, is_favorite = ?5, \
         favorite_order = ?6, content_rating = ?7, loudness_profile = ?8, misleading = ?9, \
         transcript = ?10, provenance = ?11, settings = ?12 WHERE id = ?1",
        params![
            clip.id,
            clip.name,
            clip.duration_ms as i64,
            clip.norm_gain_db as f64,
            clip.is_favorite as i64,
            clip.favorite_order.map(i64::from),
            enum_str(&clip.content_rating),
            enum_str(&clip.loudness_profile),
            clip.misleading as i64,
            clip.transcript,
            provenance,
            to_json(&clip.settings)?,
        ],
    )
    .db()?;
    replace_tags(conn, &clip.id, &clip.tags)?;
    Ok(())
}

/// Replace all stored tags of a clip.
pub(crate) fn replace_tags(conn: &Connection, id: &str, tags: &BTreeMap<Facet, Vec<String>>) -> Result<()> {
    conn.prepare_cached("DELETE FROM clip_tags WHERE clip_id = ?1").db()?.execute([id]).db()?;
    let mut insert = conn
        .prepare_cached("INSERT OR IGNORE INTO clip_tags (clip_id, facet, value, position) VALUES (?1, ?2, ?3, ?4)")
        .db()?;
    for (facet, values) in tags {
        if facet.is_derived() {
            continue;
        }
        for (position, value) in values.iter().enumerate() {
            insert.execute(params![id, facet.key(), value, position as i64]).db()?;
        }
    }
    Ok(())
}

/// Number of decoded source frames recorded at import.
pub(crate) fn source_frames(conn: &Connection, id: &str) -> Result<u64> {
    let frames: Option<i64> =
        conn.query_row("SELECT source_frames FROM clips WHERE id = ?1", [id], |r| r.get(0)).optional().db()?;
    frames.map(|f| f.max(0) as u64).ok_or_else(|| LibraryError::NotFound(format!("clip {id}")))
}

/// Id of an existing clip whose original file has the given SHA-256 (hex).
pub(crate) fn clip_with_hash(conn: &Connection, hash: &str) -> Result<Option<String>> {
    if hash.is_empty() {
        return Ok(None);
    }
    conn.query_row("SELECT id FROM clips WHERE content_hash = ?1 ORDER BY created_at LIMIT 1", [hash], |r| r.get(0))
        .optional()
        .db()
}

/// Whether a clip with this id exists.
pub(crate) fn clip_exists(conn: &Connection, id: &str) -> Result<bool> {
    conn.prepare_cached("SELECT EXISTS (SELECT 1 FROM clips WHERE id = ?1)")
        .db()?
        .query_row([id], |r| r.get::<_, bool>(0))
        .db()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sounder_model::{ContentRating, LoudnessProfile};

    #[test]
    fn migrations_are_idempotent() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        migrate(&mut conn).unwrap();
        let v: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, schema_version());
        assert_eq!(get_meta(&conn, META_LIBRARY_VERSION).unwrap().as_deref(), Some("0"));
    }

    #[test]
    fn newer_schema_is_rejected() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 999).unwrap();
        assert!(matches!(migrate(&mut conn), Err(LibraryError::Db(_))));
    }

    #[test]
    fn enum_round_trip() {
        assert_eq!(enum_str(&ContentRating::Explicit), "explicit");
        assert_eq!(enum_str(&LoudnessProfile::EarRape), "earRape");
        assert_eq!(enum_parse::<LoudnessProfile>("earRape"), LoudnessProfile::EarRape);
        assert_eq!(enum_parse::<ContentRating>("garbage"), ContentRating::Clean);
    }

    #[test]
    fn meta_upsert() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        set_meta(&conn, "k", "1").unwrap();
        set_meta(&conn, "k", "2").unwrap();
        assert_eq!(get_meta(&conn, "k").unwrap().as_deref(), Some("2"));
        assert_eq!(get_meta(&conn, "missing").unwrap(), None);
    }
}
