//! `settings.json`: tolerant load (defaults for missing fields/files, corrupt files backed up)
//! and atomic save (write temp file, fsync, rename).

use std::io::Write;
use std::path::{Path, PathBuf};

use sounder_model::Settings;

use crate::{Library, LibraryError, Result, cache};

const FILE_NAME: &str = "settings.json";
const BACKUP_NAME: &str = "settings.json.bak";

/// Read settings from `path`. Missing file -> defaults. Unreadable/corrupt file -> defaults and
/// the file is moved to `backup` so the user's data is not lost.
pub(crate) fn load_from(path: &Path, backup: &Path) -> Settings {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Settings::default(),
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "could not read settings; using defaults");
            backup_corrupt(path, backup);
            return Settings::default();
        }
    };
    match serde_json::from_str::<Settings>(&text) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "corrupt settings; backed up and using defaults");
            backup_corrupt(path, backup);
            Settings::default()
        }
    }
}

fn backup_corrupt(path: &Path, backup: &Path) {
    if let Err(e) = std::fs::rename(path, backup) {
        tracing::warn!(path = %path.display(), error = %e, "could not back up corrupt settings");
    }
}

/// Write `bytes` to `path` atomically (sibling temp file + fsync + rename).
pub(crate) fn atomic_write(path: &Path, temp: &Path, bytes: &[u8]) -> Result<()> {
    let result = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(temp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(temp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result.map_err(LibraryError::from)
}

impl Library {
    fn settings_path(&self) -> PathBuf {
        self.root.join(FILE_NAME)
    }

    fn apply_library_settings(&self, settings: &Settings) {
        *self.lib_settings.write() = settings.library.clone();
        self.cache.lock().set_budget(cache::budget_bytes(settings.library.audio_cache_mb));
    }

    /// Load `settings.json` (defaults for missing/corrupt files; a corrupt file is backed up to
    /// `settings.json.bak`). Also refreshes the library's cached loudness target and cache budget.
    pub fn load_settings(&self) -> Settings {
        let settings = load_from(&self.settings_path(), &self.root.join(BACKUP_NAME));
        self.apply_library_settings(&settings);
        settings
    }

    /// Atomically write `settings.json` (write temp + rename).
    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        let json = serde_json::to_vec_pretty(settings)
            .map_err(|e| LibraryError::Invalid(format!("could not serialize settings: {e}")))?;
        let temp = self.root.join(format!("{FILE_NAME}.{}.tmp", uuid::Uuid::new_v4().simple()));
        atomic_write(&self.settings_path(), &temp, &json)?;
        self.apply_library_settings(settings);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let s = load_from(&dir.path().join("nope.json"), &dir.path().join("nope.bak"));
        assert_eq!(s, Settings::default());
        assert!(!dir.path().join("nope.bak").exists());
    }

    #[test]
    fn corrupt_file_is_backed_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.json");
        let backup = dir.path().join("s.json.bak");
        std::fs::write(&path, b"{ not json").unwrap();
        assert_eq!(load_from(&path, &backup), Settings::default());
        assert!(!path.exists());
        assert_eq!(std::fs::read(&backup).unwrap(), b"{ not json");
    }

    #[test]
    fn partial_file_fills_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.json");
        std::fs::write(&path, br#"{"library":{"showExplicit":true}}"#).unwrap();
        let s = load_from(&path, &dir.path().join("b"));
        assert!(s.library.show_explicit);
        assert_eq!(s.library.audio_cache_mb, 256);
    }

    #[test]
    fn atomic_write_replaces() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        let tmp = dir.path().join("f.tmp");
        atomic_write(&path, &tmp, b"one").unwrap();
        atomic_write(&path, &tmp, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert!(!tmp.exists());
    }
}
