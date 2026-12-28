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

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sounder_model::deck::{DeckClip, DeckPage};
use sounder_model::{
    Clip, ClipId, ClipPage, ClipPatch, ClipQuery, Collection, CollectionId, DeckSettings, DeviceId, Facet, Hotkey,
    HotkeyId, ImportOptions, ImportResult, PairedDevice, Preset, PresetId, Profile, ProfileId, Settings, Visibility,
};

#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("database error: {0}")]
    Db(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("could not decode audio: {0}")]
    Decode(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid: {0}")]
    Invalid(String),
}

pub type Result<T, E = LibraryError> = std::result::Result<T, E>;

/// Change notification. `version` is the library version after the change.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LibraryChange {
    pub version: u64,
    /// Clips created or modified (including favorite changes).
    pub upserted: Vec<ClipId>,
    pub deleted: Vec<ClipId>,
    /// Collections or favorites order changed (deck pages must be rebuilt).
    pub pages_changed: bool,
    pub hotkeys_changed: bool,
    pub presets_changed: bool,
    pub profiles_changed: bool,
}

type Listener = Box<dyn Fn(&LibraryChange) + Send + Sync>;

pub struct Library {
    root: PathBuf,
    listeners: parking_lot::RwLock<Vec<Listener>>,
}

impl Library {
    /// Open (creating/migrating if needed) the library at `root`.
    pub fn open(root: &Path) -> Result<Arc<Self>> {
        std::fs::create_dir_all(root.join("clips"))?;
        Ok(Arc::new(Self { root: root.to_path_buf(), listeners: Default::default() }))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn clips_dir(&self) -> PathBuf {
        self.root.join("clips")
    }

    pub fn version(&self) -> u64 {
        0
    }

    pub fn on_change(&self, listener: Box<dyn Fn(&LibraryChange) + Send + Sync>) {
        self.listeners.write().push(listener);
    }

    // ---------- settings ----------

    /// Load `settings.json` (defaults for missing/corrupt files; a corrupt file is backed up).
    pub fn load_settings(&self) -> Settings {
        Settings::default()
    }

    /// Atomically write `settings.json` (write temp + rename).
    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        let _ = settings;
        Ok(())
    }

    // ---------- import ----------

    /// Import one audio file: copy into `clips/`, decode, measure loudness, auto-trim silence
    /// (as non-destructive `start_ms`/`end_ms`), compute `norm_gain_db`, auto-tag (PRD §8.3).
    pub fn import_file(&self, path: &Path, opts: &ImportOptions) -> ImportResult {
        let _ = opts;
        ImportResult { input: path.display().to_string(), clip: None, error: Some("not implemented".into()), warnings: vec![] }
    }

    /// Import from memory (`file_name_hint` gives the extension, e.g. `vine.mp3`).
    pub fn import_bytes(&self, file_name_hint: &str, bytes: &[u8], opts: &ImportOptions) -> ImportResult {
        let _ = (bytes, opts);
        ImportResult { input: file_name_hint.into(), clip: None, error: Some("not implemented".into()), warnings: vec![] }
    }

    /// Import raw mono samples (starter pack, recordings); stored as 16-bit WAV.
    pub fn import_samples(&self, name: &str, samples: &[f32], sample_rate: u32, opts: &ImportOptions) -> ImportResult {
        let _ = (samples, sample_rate, opts);
        ImportResult { input: name.into(), clip: None, error: Some("not implemented".into()), warnings: vec![] }
    }

    /// Install the procedural starter pack once (idempotent, keyed by `StarterSound::key`).
    /// Returns the number of clips added.
    pub fn install_starter_pack(&self) -> Result<usize> {
        Ok(0)
    }

    // ---------- clips ----------

    pub fn get_clip(&self, id: &str) -> Result<Option<Clip>> {
        let _ = id;
        Ok(None)
    }

    pub fn all_clips(&self) -> Result<Vec<Clip>> {
        Ok(Vec::new())
    }

    /// Filtered, sorted, paginated query (facets AND, values within a facet OR, fuzzy text over
    /// name/tags/transcript/source via nucleo) plus facet counts. `vis` is applied unless
    /// `query.visibility` overrides it.
    pub fn query(&self, query: &ClipQuery, vis: &Visibility) -> Result<ClipPage> {
        let _ = (query, vis);
        Ok(ClipPage::default())
    }

    /// Stored + derived facet values for a clip (derived: length, loudness, source, license,
    /// contentRating, status).
    pub fn clip_facets(&self, clip: &Clip) -> BTreeMap<Facet, Vec<String>> {
        clip.tags.clone()
    }

    pub fn update_clip(&self, id: &str, patch: &ClipPatch) -> Result<Clip> {
        let _ = patch;
        Err(LibraryError::NotFound(id.into()))
    }

    /// Delete clips and their files; also removes them from collections and hotkey macros.
    pub fn delete_clips(&self, ids: &[ClipId]) -> Result<()> {
        let _ = ids;
        Ok(())
    }

    pub fn set_favorite(&self, id: &str, favorite: bool) -> Result<Clip> {
        let _ = favorite;
        Err(LibraryError::NotFound(id.into()))
    }

    pub fn toggle_favorite(&self, id: &str) -> Result<Clip> {
        Err(LibraryError::NotFound(id.into()))
    }

    /// Set favorite order to the given sequence (ids not listed keep their relative order after).
    pub fn reorder_favorites(&self, ids: &[ClipId]) -> Result<()> {
        let _ = ids;
        Ok(())
    }

    /// Increment play count and set `last_played_at` (no version bump).
    pub fn record_play(&self, id: &str) -> Result<()> {
        let _ = id;
        Ok(())
    }

    /// Rendered playback buffer (48 kHz mono, clip settings + normalization applied). Cached.
    pub fn playback_buffer(&self, id: &str) -> Result<Arc<[f32]>> {
        Err(LibraryError::NotFound(id.into()))
    }

    /// Mono 16-bit WAV of the rendered clip at `sample_rate`, truncated to `max_ms`.
    pub fn render_wav(&self, id: &str, sample_rate: u32, max_ms: Option<u32>) -> Result<Vec<u8>> {
        let _ = (sample_rate, max_ms);
        Err(LibraryError::NotFound(id.into()))
    }

    /// Waveform peaks of the *source* (so the trim editor can show the full file).
    pub fn waveform(&self, id: &str, buckets: usize) -> Result<Vec<f32>> {
        let _ = buckets;
        Err(LibraryError::NotFound(id.into()))
    }

    pub fn clip_path(&self, id: &str) -> Result<PathBuf> {
        Err(LibraryError::NotFound(id.into()))
    }

    // ---------- collections ----------

    pub fn collections(&self) -> Result<Vec<Collection>> {
        Ok(Vec::new())
    }

    /// Create (empty `id`) or update a collection.
    pub fn save_collection(&self, collection: &Collection) -> Result<Collection> {
        Ok(collection.clone())
    }

    pub fn delete_collection(&self, id: &str) -> Result<()> {
        let _ = id;
        Ok(())
    }

    /// Append clips to a manual collection (duplicates ignored).
    pub fn add_to_collection(&self, id: &str, clip_ids: &[ClipId]) -> Result<Collection> {
        let _ = clip_ids;
        Err(LibraryError::NotFound(id.into()))
    }

    pub fn remove_from_collection(&self, id: &str, clip_ids: &[ClipId]) -> Result<Collection> {
        let _ = clip_ids;
        Err(LibraryError::NotFound(id.into()))
    }

    /// Member clip ids in order (smart collections are evaluated with `vis`).
    pub fn collection_clip_ids(&self, id: &CollectionId, vis: &Visibility) -> Result<Vec<ClipId>> {
        let _ = vis;
        Err(LibraryError::NotFound(id.clone()))
    }

    // ---------- presets ----------

    /// Built-in presets (from `sounder_dsp::presets`) followed by user presets.
    pub fn presets(&self) -> Result<Vec<Preset>> {
        Ok(sounder_dsp::presets::builtin_presets())
    }

    pub fn get_preset(&self, id: &str) -> Result<Option<Preset>> {
        Ok(self.presets()?.into_iter().find(|p| p.id == id))
    }

    /// Create (empty `id`) or update a user preset. Built-ins can't be modified: saving one with
    /// `builtin = true` creates a copy.
    pub fn save_preset(&self, preset: &Preset) -> Result<Preset> {
        Ok(preset.clone())
    }

    pub fn delete_preset(&self, id: &PresetId) -> Result<()> {
        let _ = id;
        Ok(())
    }

    // ---------- hotkeys ----------

    pub fn hotkeys(&self) -> Result<Vec<Hotkey>> {
        Ok(Vec::new())
    }

    pub fn save_hotkey(&self, hotkey: &Hotkey) -> Result<Hotkey> {
        Ok(hotkey.clone())
    }

    pub fn delete_hotkey(&self, id: &HotkeyId) -> Result<()> {
        let _ = id;
        Ok(())
    }

    // ---------- profiles ----------

    /// Built-in profiles (from `sounder_model::builtin_profiles`, with user overrides applied)
    /// followed by user profiles.
    pub fn profiles(&self) -> Result<Vec<Profile>> {
        Ok(sounder_model::builtin_profiles())
    }

    pub fn save_profile(&self, profile: &Profile) -> Result<Profile> {
        Ok(profile.clone())
    }

    /// User profiles only; built-ins can't be deleted.
    pub fn delete_profile(&self, id: &ProfileId) -> Result<()> {
        let _ = id;
        Ok(())
    }

    // ---------- paired deck devices ----------

    pub fn paired_devices(&self) -> Result<Vec<PairedDevice>> {
        Ok(Vec::new())
    }

    /// Register a device; returns it plus the bearer token (only its SHA-256 is stored).
    pub fn add_paired_device(&self, name: &str, platform: &str) -> Result<(PairedDevice, String)> {
        let _ = (name, platform);
        Err(LibraryError::Invalid("not implemented".into()))
    }

    /// Constant-time token check.
    pub fn verify_device_token(&self, id: &DeviceId, token: &str) -> Result<bool> {
        let _ = (id, token);
        Ok(false)
    }

    pub fn touch_device(&self, id: &DeviceId) -> Result<()> {
        let _ = id;
        Ok(())
    }

    pub fn remove_paired_device(&self, id: &DeviceId) -> Result<()> {
        let _ = id;
        Ok(())
    }

    // ---------- deck projections ----------

    /// Every visible clip as the deck sees it (hotkey label from the first enabled hotkey with a
    /// `playClip` step for the clip).
    pub fn deck_clips(&self, vis: &Visibility) -> Result<Vec<DeckClip>> {
        let _ = vis;
        Ok(Vec::new())
    }

    pub fn deck_clip(&self, id: &str, vis: &Visibility) -> Result<Option<DeckClip>> {
        let _ = (id, vis);
        Ok(None)
    }

    /// Deck pages: Favorites (if enabled), then `on_deck` collections, then one page per Valorant
    /// agent with clips (if enabled), then Recent (last 24 played).
    pub fn deck_pages(&self, vis: &Visibility, deck: &DeckSettings) -> Result<Vec<DeckPage>> {
        let _ = (vis, deck);
        Ok(Vec::new())
    }

    // ---------- packs ----------

    /// Write a `.sounderpack` (zip: `pack.json` manifest with clip metadata + original audio files).
    pub fn export_pack(&self, ids: &[ClipId], dest: &Path) -> Result<()> {
        let _ = (ids, dest);
        Err(LibraryError::Invalid("not implemented".into()))
    }

    pub fn import_pack(&self, path: &Path) -> Result<Vec<ImportResult>> {
        let _ = path;
        Err(LibraryError::Invalid("not implemented".into()))
    }
}
