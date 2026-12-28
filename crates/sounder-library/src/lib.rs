//! Sounder clip library (PRD §6.4, §10.4).
//!
//! On-disk layout under the library root (the app data dir):
//! ```text
//! library.db          SQLite (WAL): clips, clip_tags, collections, collection_items, presets,
//!                     hotkeys, profiles, paired_devices, meta(schema_version, library_version, …)
//! clips/<clip-id>.<ext>   original imported files (non-destructive editing)
//! settings.json       Settings document
//! ```
//!
//! * Every mutation of clips/collections/hotkeys bumps the **library version** and notifies
//!   [`Library::on_change`] listeners (the deck server turns these into `libraryDelta`s).
//!   Play counts do **not** bump the version.
//! * Decoding uses symphonia (mp3, wav, ogg/vorbis, flac, aac/m4a, aiff…). Opus is not supported by
//!   symphonia: such imports fail with a clear error unless they were converted by yt-dlp/ffmpeg first.
//! * Rendered playback buffers (48 kHz mono, settings applied) are LRU-cached within
//!   `LibrarySettings::audio_cache_mb`.
//! * Thread-safe: `Library` is `Send + Sync`; share it as `Arc<Library>`.
//!
//! Listeners registered with [`Library::on_change`] are called synchronously on the thread that
//! performed the mutation, after the transaction committed and after the database lock was
//! released, so they may call back into the library. When several threads mutate concurrently the
//! notifications can arrive out of order; use [`LibraryChange::version`] to order them.

mod audio;
mod autotag;
mod cache;
mod clips;
mod collections;
mod db;
mod deck;
mod decode;
mod devices;
mod facets;
mod hotkeys;
mod ids;
mod import;
mod pack;
mod presets;
mod profiles;
mod query;
mod search;
mod settings;
mod wav;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::{Mutex, RwLock};
use rusqlite::Connection;
use sounder_model::{ClipId, LibrarySettings};

/// Errors returned by the library.
#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    /// SQLite failure (or a corrupt row).
    #[error("database error: {0}")]
    Db(String),
    /// File system failure.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// The audio could not be decoded (unsupported format/codec, corrupt data, no audio track).
    #[error("could not decode audio: {0}")]
    Decode(String),
    /// The referenced clip/collection/preset/hotkey/profile/device does not exist.
    #[error("not found: {0}")]
    NotFound(String),
    /// The request was rejected (validation failure, read-only built-in, limits exceeded).
    #[error("invalid: {0}")]
    Invalid(String),
}

/// Result alias used by the library.
pub type Result<T, E = LibraryError> = std::result::Result<T, E>;

/// Change notification. `version` is the library version after the change.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LibraryChange {
    /// Library version after the change (strictly increasing, persisted across restarts).
    pub version: u64,
    /// Clips created or modified (including favorite changes).
    pub upserted: Vec<ClipId>,
    /// Clips that were deleted.
    pub deleted: Vec<ClipId>,
    /// Collections or favorites order changed (deck pages must be rebuilt).
    pub pages_changed: bool,
    /// Hotkeys were created, modified or deleted.
    pub hotkeys_changed: bool,
    /// User presets were created, modified or deleted.
    pub presets_changed: bool,
    /// Profiles (or built-in profile overrides) were created, modified or deleted.
    pub profiles_changed: bool,
}

type Listener = Arc<dyn Fn(&LibraryChange) + Send + Sync>;

/// The clip library. Open it once per process with [`Library::open`] and share the `Arc`.
pub struct Library {
    root: PathBuf,
    conn: Mutex<Connection>,
    version: AtomicU64,
    listeners: RwLock<Vec<Listener>>,
    cache: Mutex<cache::AudioCache>,
    lib_settings: RwLock<LibrarySettings>,
    starter_lock: Mutex<()>,
}

/// Accumulates what a mutation changed; turned into a [`LibraryChange`] after commit.
#[derive(Debug, Default)]
pub(crate) struct Change {
    changed: bool,
    upserted: Vec<ClipId>,
    deleted: Vec<ClipId>,
    pages: bool,
    hotkeys: bool,
    presets: bool,
    profiles: bool,
    /// Clips whose cached audio must be dropped once the transaction committed.
    invalidate: Vec<ClipId>,
    /// Clips whose rendered (settings-dependent) buffers must be dropped.
    invalidate_rendered: Vec<ClipId>,
    /// Files to delete once the transaction committed.
    remove_files: Vec<PathBuf>,
}

impl Change {
    pub(crate) fn upsert(&mut self, id: impl Into<ClipId>) {
        self.changed = true;
        self.upserted.push(id.into());
    }

    pub(crate) fn delete(&mut self, id: impl Into<ClipId>) {
        self.changed = true;
        self.deleted.push(id.into());
    }

    pub(crate) fn pages(&mut self) {
        self.changed = true;
        self.pages = true;
    }

    pub(crate) fn hotkeys(&mut self) {
        self.changed = true;
        self.hotkeys = true;
    }

    pub(crate) fn presets(&mut self) {
        self.changed = true;
        self.presets = true;
    }

    pub(crate) fn profiles(&mut self) {
        self.changed = true;
        self.profiles = true;
    }

    pub(crate) fn invalidate(&mut self, id: impl Into<ClipId>) {
        self.invalidate.push(id.into());
    }

    pub(crate) fn invalidate_rendered(&mut self, id: impl Into<ClipId>) {
        self.invalidate_rendered.push(id.into());
    }

    pub(crate) fn remove_file(&mut self, path: PathBuf) {
        self.remove_files.push(path);
    }

    fn into_notice(self, version: u64) -> LibraryChange {
        let mut deleted: Vec<ClipId> = Vec::with_capacity(self.deleted.len());
        for id in self.deleted {
            if !deleted.contains(&id) {
                deleted.push(id);
            }
        }
        let mut upserted: Vec<ClipId> = Vec::with_capacity(self.upserted.len());
        for id in self.upserted {
            if !upserted.contains(&id) && !deleted.contains(&id) {
                upserted.push(id);
            }
        }
        LibraryChange {
            version,
            upserted,
            deleted,
            pages_changed: self.pages,
            hotkeys_changed: self.hotkeys,
            presets_changed: self.presets,
            profiles_changed: self.profiles,
        }
    }
}

/// Maps foreign errors into [`LibraryError::Db`].
pub(crate) trait DbResultExt<T> {
    fn db(self) -> Result<T>;
}

impl<T> DbResultExt<T> for rusqlite::Result<T> {
    fn db(self) -> Result<T> {
        self.map_err(|e| LibraryError::Db(e.to_string()))
    }
}

impl Library {
    /// Open (creating/migrating if needed) the library at `root`.
    pub fn open(root: &Path) -> Result<Arc<Self>> {
        let clips_dir = root.join("clips");
        std::fs::create_dir_all(&clips_dir)?;
        import::remove_stale_temp_files(&clips_dir);
        let conn = db::open(&root.join("library.db"))?;
        let version = db::get_meta(&conn, db::META_LIBRARY_VERSION)?
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let defaults = LibrarySettings::default();
        let library = Self {
            root: root.to_path_buf(),
            conn: Mutex::new(conn),
            version: AtomicU64::new(version),
            listeners: RwLock::new(Vec::new()),
            cache: Mutex::new(cache::AudioCache::new(cache::budget_bytes(defaults.audio_cache_mb))),
            lib_settings: RwLock::new(defaults),
            starter_lock: Mutex::new(()),
        };
        // Primes the cached library settings (cache budget, loudness target).
        let _ = library.load_settings();
        Ok(Arc::new(library))
    }

    /// The library root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Directory holding the original clip files.
    pub fn clips_dir(&self) -> PathBuf {
        self.root.join("clips")
    }

    /// Current library version (bumped by every committed mutation except play counts).
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::SeqCst)
    }

    /// Register a change listener (see the crate docs for the calling convention).
    pub fn on_change(&self, listener: Box<dyn Fn(&LibraryChange) + Send + Sync>) {
        self.listeners.write().push(Arc::from(listener));
    }

    /// Run a read-only operation on the connection.
    pub(crate) fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let conn = self.conn.lock();
        f(&conn)
    }

    /// Run a mutation inside one transaction. When the returned [`Change`] reports a change the
    /// library version is bumped in the same transaction; after commit the side effects (cache
    /// invalidation, file removal) run and listeners are notified.
    pub(crate) fn write<T>(&self, f: impl FnOnce(&Connection) -> Result<(T, Change)>) -> Result<T> {
        let (value, change, version) = {
            let mut conn = self.conn.lock();
            let tx = conn.transaction().db()?;
            let (value, change) = f(&tx)?;
            let mut version = None;
            if change.changed {
                let next = self.version.load(Ordering::SeqCst) + 1;
                db::set_meta(&tx, db::META_LIBRARY_VERSION, &next.to_string())?;
                tx.commit().db()?;
                self.version.store(next, Ordering::SeqCst);
                version = Some(next);
            } else {
                tx.commit().db()?;
            }
            (value, change, version)
        };
        if !change.invalidate.is_empty() || !change.invalidate_rendered.is_empty() {
            let mut cache = self.cache.lock();
            for id in &change.invalidate {
                cache.invalidate_clip(id);
            }
            for id in &change.invalidate_rendered {
                cache.invalidate_rendered(id);
            }
        }
        for path in &change.remove_files {
            if let Err(e) = std::fs::remove_file(path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(path = %path.display(), error = %e, "could not remove clip file");
            }
        }
        if let Some(version) = version {
            self.notify(&change.into_notice(version));
        }
        Ok(value)
    }

    fn notify(&self, change: &LibraryChange) {
        let listeners: Vec<Listener> = self.listeners.read().clone();
        for listener in listeners {
            let call = std::panic::AssertUnwindSafe(|| listener(change));
            if std::panic::catch_unwind(call).is_err() {
                tracing::error!(version = change.version, "library change listener panicked");
            }
        }
    }

    /// Cached copy of the library section of the settings (updated by load/save).
    pub(crate) fn library_settings(&self) -> LibrarySettings {
        self.lib_settings.read().clone()
    }
}

#[cfg(test)]
mod lib_tests {
    use super::*;

    #[test]
    fn library_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Library>();
        assert_send_sync::<Arc<Library>>();
    }

    #[test]
    fn change_notice_dedupes_and_drops_deleted_from_upserted() {
        let mut c = Change::default();
        c.upsert("a");
        c.upsert("a");
        c.upsert("b");
        c.delete("b");
        c.delete("b");
        c.pages();
        let n = c.into_notice(7);
        assert_eq!(n.version, 7);
        assert_eq!(n.upserted, vec!["a".to_string()]);
        assert_eq!(n.deleted, vec!["b".to_string()]);
        assert!(n.pages_changed);
        assert!(!n.hotkeys_changed);
    }
}
