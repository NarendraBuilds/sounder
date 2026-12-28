//! The app core: owns the engine, library, content service, deck server and hotkeys, and turns
//! UI commands, hotkeys, deck messages and engine events into coordinated state changes.
//!
//! Methods are synchronous unless they need the network or the deck server; they may touch the
//! disk (library), so async callers run them on the blocking pool ([`AppCore::run_blocking`]).
//! UI notifications go through a [`UiSink`]; `app://state` emissions are coalesced by a
//! background task so bursts (volume drags) produce one event.

mod audio;
mod clips;
mod deck;
mod hotkey_glue;
mod imports;
mod library_sync;
#[cfg(test)]
mod library_tests;
mod playback;
mod profiles;
mod settings;
mod voice_lines;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod voice_line_tests;

pub use deck::DeckBridge;
pub use imports::{apply_freesound_hit, merge_download_options, tool_paths};

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use parking_lot::{Mutex, RwLock};
use sounder_content::ContentService;
use sounder_engine::Engine;
use sounder_library::{Library, LibraryChange, LibraryError};
use sounder_model::{AppState, ClipId, EngineStatus, Profile, Settings, Toast, ToastLevel};
use tokio::runtime::Handle;
use tokio::sync::{Notify, mpsc};

use crate::events::{EV_STATE, EV_TOAST, UiSink, emit};
use crate::hotkeys::HotkeyService;
use crate::hotkeys::macros::MacroCancel;
use crate::platform::Platform;
use crate::spam_guard::SpamGuardState;

/// Debounce for settings writes triggered by live controls.
const SAVE_DEBOUNCE: Duration = Duration::from_millis(300);
/// Coalescing window for `app://state`.
const STATE_COALESCE: Duration = Duration::from_millis(30);
/// Coalescing window for deck `state` broadcasts.
const DECK_STATE_COALESCE: Duration = Duration::from_millis(40);
/// Coalescing window for "clips were played" notifications (recents, play counts, deck Recent page).
const PLAYS_COALESCE: Duration = Duration::from_millis(500);

/// Errors returned by core operations (shown to the user as-is).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CoreError {
    /// The referenced clip / preset / profile / … does not exist.
    #[error("{0}")]
    NotFound(String),
    /// The request was malformed or not allowed.
    #[error("{0}")]
    Invalid(String),
    /// The operation failed.
    #[error("{0}")]
    Failed(String),
}

impl From<LibraryError> for CoreError {
    fn from(e: LibraryError) -> Self {
        match e {
            LibraryError::NotFound(what) => CoreError::NotFound(format!("Not found: {what}")),
            LibraryError::Invalid(why) => CoreError::Invalid(why),
            other => CoreError::Failed(other.to_string()),
        }
    }
}

/// Result of core operations.
pub type CoreResult<T> = Result<T, CoreError>;

/// Everything the core is built from.
pub struct CoreParts {
    /// Audio engine handle.
    pub engine: Engine,
    /// Clip library.
    pub library: Arc<Library>,
    /// Explore / download service, or why it is unavailable.
    pub content: Result<Arc<ContentService>, String>,
    /// App data directory (library root).
    pub data_dir: PathBuf,
    /// Where UI events go.
    pub sink: Arc<dyn UiSink>,
    /// OS services.
    pub platform: Arc<dyn Platform>,
    /// Global hotkey runtime.
    pub hotkeys: Arc<HotkeyService>,
    /// Tokio runtime used for background tasks.
    pub rt: Handle,
    /// App version shown in the UI and sent to decks.
    pub app_version: String,
    /// Initial (sanitized) settings.
    pub settings: Settings,
}

/// Wake-ups for the coalescing background tasks.
#[derive(Default)]
struct Signals {
    save: Notify,
    state: Notify,
    deck_state: Notify,
    plays: Notify,
}

/// Work for the library-change forwarder. Plays bump no library version, but they change
/// recents, play counts and the deck's Recent page; they are queued here so their deck update
/// is ordered with real changes.
enum LibEvent {
    Change(LibraryChange),
    Plays,
}

/// Plays recorded since the last plays notification.
#[derive(Debug, Default)]
struct PendingPlays {
    pending: bool,
    /// Clips played for the first time (their derived `never-played` facet changed).
    first: Vec<ClipId>,
}

/// A hold-to-play clip: whether its trigger is still held and the voices it started.
#[derive(Debug, Default)]
struct Hold {
    held: bool,
    voices: Vec<u64>,
    /// The latest press that (re)started this hold.
    pressed_at: Option<Instant>,
}

/// How long a release that found no hold is remembered (a press may still be in flight).
const EARLY_RELEASE_TTL: Duration = Duration::from_secs(10);

/// Hold-to-play bookkeeping.
#[derive(Debug, Default)]
struct Holds {
    clips: HashMap<ClipId, Hold>,
    /// Releases that arrived while no hold existed: a press still being processed must not
    /// start holding after its release was already handled.
    early: HashMap<ClipId, Instant>,
}

impl Holds {
    fn clear(&mut self) {
        self.clips.clear();
        self.early.clear();
    }

    fn note_early_release(&mut self, clip_id: &str, at: Instant) {
        self.early.retain(|_, t| at.saturating_duration_since(*t) < EARLY_RELEASE_TTL);
        self.early.insert(clip_id.to_string(), at);
    }

    /// Start holding `clip_id` for a press made at `pressed_at`; false when that press was
    /// already released.
    fn begin(&mut self, clip_id: &str, pressed_at: Instant) -> bool {
        if self.early.remove(clip_id).is_some_and(|released| released >= pressed_at) {
            return false;
        }
        let hold = self.clips.entry(clip_id.to_string()).or_default();
        hold.held = true;
        hold.pressed_at = Some(hold.pressed_at.map_or(pressed_at, |t| t.max(pressed_at)));
        true
    }
}

/// The latest run of a user hotkey's macro (its release is ordered after its plays).
struct MacroRun {
    seq: u64,
    task: Option<tokio::task::JoinHandle<()>>,
    /// Clips the run picked at random (released with the hotkey, like its `PlayClip` clips).
    started: crate::hotkeys::macros::StartedClips,
}

/// The app core. Shared as `Arc<AppCore>` (Tauri managed state).
pub struct AppCore {
    me: Weak<AppCore>,
    engine: Engine,
    library: Arc<Library>,
    content: Result<Arc<ContentService>, String>,
    data_dir: PathBuf,
    sink: Arc<dyn UiSink>,
    platform: Arc<dyn Platform>,
    hotkeys: Arc<HotkeyService>,
    rt: Handle,
    app_version: String,
    own_exe: Option<String>,
    settings: RwLock<Settings>,
    save_dirty: AtomicBool,
    signals: Arc<Signals>,
    engine_status: RwLock<EngineStatus>,
    profiles: RwLock<Vec<Profile>>,
    active_profile: RwLock<String>,
    profile_auto: AtomicBool,
    profile_switch: Mutex<()>,
    spam: Mutex<SpamGuardState>,
    holds: Mutex<Holds>,
    preview_voice: Mutex<Option<u64>>,
    macros: MacroCancel,
    macro_runs: Mutex<HashMap<String, MacroRun>>,
    macro_seq: AtomicU64,
    auto_ptt: Mutex<Option<String>>,
    auto_ptt_warned: AtomicBool,
    agents: RwLock<Option<Vec<(String, String, String)>>>,
    gate_open: AtomicBool,
    /// A preset-editor audition is engaged (`audition_chain(Some)`); see `end_audition`.
    auditioning: AtomicBool,
    shutting_down: AtomicBool,
    background_started: AtomicBool,
    deck: deck::DeckRuntime,
    lib_tx: mpsc::UnboundedSender<LibEvent>,
    lib_rx: Mutex<Option<mpsc::UnboundedReceiver<LibEvent>>>,
    plays: Mutex<PendingPlays>,
    /// Valorant Wiki voice-line imports (download slots, cancellation, in-flight lines).
    voice_lines: voice_lines::VoiceLineJobs,
}

impl AppCore {
    /// Build the core. Background work starts with [`AppCore::start_background`].
    pub fn new(parts: CoreParts) -> Arc<Self> {
        let profiles = parts.library.profiles().unwrap_or_else(|e| {
            tracing::warn!("could not load profiles: {e}");
            sounder_model::builtin_profiles()
        });
        let initial_profile = crate::profiles::resolve_profile(
            &profiles,
            parts.settings.ui.pinned_profile_id.as_deref(),
            None,
            sounder_model::DEFAULT_PROFILE_ID,
            None,
        );
        let (lib_tx, lib_rx) = mpsc::unbounded_channel();
        let change_tx = lib_tx.clone();
        parts.library.on_change(Box::new(move |change: &LibraryChange| {
            let _ = change_tx.send(LibEvent::Change(change.clone()));
        }));
        let own_exe = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
        let deck = deck::DeckRuntime::new(&parts.data_dir, parts.library.version());
        Arc::new_cyclic(|me| Self {
            me: me.clone(),
            engine: parts.engine,
            library: parts.library,
            content: parts.content,
            data_dir: parts.data_dir,
            sink: parts.sink,
            platform: parts.platform,
            hotkeys: parts.hotkeys,
            rt: parts.rt,
            app_version: parts.app_version,
            own_exe,
            settings: RwLock::new(parts.settings),
            save_dirty: AtomicBool::new(false),
            signals: Arc::new(Signals::default()),
            engine_status: RwLock::new(EngineStatus::default()),
            profiles: RwLock::new(profiles),
            active_profile: RwLock::new(initial_profile.profile_id),
            profile_auto: AtomicBool::new(initial_profile.auto),
            profile_switch: Mutex::new(()),
            spam: Mutex::new(SpamGuardState::new()),
            holds: Mutex::new(Holds::default()),
            preview_voice: Mutex::new(None),
            macros: MacroCancel::new(),
            macro_runs: Mutex::new(HashMap::new()),
            macro_seq: AtomicU64::new(0),
            auto_ptt: Mutex::new(None),
            auto_ptt_warned: AtomicBool::new(false),
            agents: RwLock::new(None),
            gate_open: AtomicBool::new(false),
            auditioning: AtomicBool::new(false),
            shutting_down: AtomicBool::new(false),
            background_started: AtomicBool::new(false),
            deck,
            lib_tx,
            lib_rx: Mutex::new(Some(lib_rx)),
            plays: Mutex::new(PendingPlays::default()),
            voice_lines: voice_lines::VoiceLineJobs::default(),
        })
    }

    /// A strong handle to this core (None only while it is being dropped).
    pub fn arc(&self) -> Option<Arc<AppCore>> {
        self.me.upgrade()
    }

    /// The tokio runtime the core spawns on.
    pub fn runtime(&self) -> &Handle {
        &self.rt
    }

    /// The audio engine.
    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// The clip library.
    pub fn library(&self) -> &Arc<Library> {
        &self.library
    }

    /// The hotkey runtime.
    pub fn hotkeys(&self) -> &Arc<HotkeyService> {
        &self.hotkeys
    }

    /// The OS services.
    pub fn platform(&self) -> &Arc<dyn Platform> {
        &self.platform
    }

    /// The UI sink.
    pub fn sink(&self) -> &Arc<dyn UiSink> {
        &self.sink
    }

    /// App data directory.
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// The content service, or why it is unavailable.
    pub fn content(&self) -> CoreResult<Arc<ContentService>> {
        self.content.clone().map_err(|e| CoreError::Failed(format!("Explore is unavailable: {e}")))
    }

    /// Run `f` on the blocking pool with a strong core handle.
    pub async fn run_blocking<T, F>(&self, f: F) -> CoreResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&AppCore) -> T + Send + 'static,
    {
        let core = self.arc().ok_or_else(|| CoreError::Failed("Sounder is shutting down".into()))?;
        tokio::task::spawn_blocking(move || f(&core))
            .await
            .map_err(|e| CoreError::Failed(format!("background task failed: {e}")))
    }

    /// Start the coalescing tasks (state, deck state, settings saver, plays), the library change
    /// forwarder and the hotkey runtime. Idempotent.
    pub fn start_background(&self) {
        if self.background_started.swap(true, Ordering::SeqCst) {
            return;
        }
        let Some(me) = self.arc() else { return };
        let handler: Arc<dyn crate::hotkeys::HotkeyHandler> = me.clone();
        self.hotkeys.start(Arc::downgrade(&handler));

        let weak = self.me.clone();
        let signals = self.signals.clone();
        self.rt.spawn(async move {
            loop {
                signals.state.notified().await;
                tokio::time::sleep(STATE_COALESCE).await;
                let Some(core) = weak.upgrade() else { break };
                let _ = tokio::task::spawn_blocking(move || {
                    let state = core.app_state();
                    emit(&*core.sink, EV_STATE, &state);
                })
                .await;
            }
        });

        let weak = self.me.clone();
        let signals = self.signals.clone();
        self.rt.spawn(async move {
            loop {
                signals.save.notified().await;
                tokio::time::sleep(SAVE_DEBOUNCE).await;
                let Some(core) = weak.upgrade() else { break };
                let _ = tokio::task::spawn_blocking(move || {
                    if let Err(e) = core.flush_settings() {
                        core.toast(ToastLevel::Error, format!("Could not save settings: {e}"));
                    }
                })
                .await;
            }
        });

        let weak = self.me.clone();
        let signals = self.signals.clone();
        self.rt.spawn(async move {
            loop {
                signals.deck_state.notified().await;
                tokio::time::sleep(DECK_STATE_COALESCE).await;
                let Some(core) = weak.upgrade() else { break };
                if core.deck_running() {
                    let msg = sounder_model::deck::ServerMsg::State(core.deck_state());
                    core.deck_broadcast(&msg);
                }
            }
        });

        // Plays go through the forwarder (not handled here) so their deck delta can't interleave
        // with a library change's.
        let weak = self.me.clone();
        let signals = self.signals.clone();
        self.rt.spawn(async move {
            loop {
                signals.plays.notified().await;
                tokio::time::sleep(PLAYS_COALESCE).await;
                let Some(core) = weak.upgrade() else { break };
                if core.lib_tx.send(LibEvent::Plays).is_err() {
                    break;
                }
            }
        });

        if let Some(mut rx) = self.lib_rx.lock().take() {
            let weak = self.me.clone();
            self.rt.spawn(async move {
                while let Some(event) = rx.recv().await {
                    let Some(core) = weak.upgrade() else { break };
                    let _ = tokio::task::spawn_blocking(move || match event {
                        LibEvent::Change(change) => core.handle_library_change(&change),
                        LibEvent::Plays => core.handle_plays(),
                    })
                    .await;
                }
            });
        }
    }

    /// Current settings.
    pub fn settings(&self) -> Settings {
        self.settings.read().clone()
    }

    /// Change settings in memory and schedule a debounced save.
    fn mutate_settings(&self, f: impl FnOnce(&mut Settings)) {
        {
            let mut s = self.settings.write();
            f(&mut s);
        }
        self.save_dirty.store(true, Ordering::SeqCst);
        self.signals.save.notify_one();
    }

    /// Write pending settings changes now.
    pub fn flush_settings(&self) -> CoreResult<()> {
        if self.save_dirty.swap(false, Ordering::SeqCst) {
            let s = self.settings();
            if let Err(e) = self.library.save_settings(&s) {
                self.save_dirty.store(true, Ordering::SeqCst);
                return Err(e.into());
            }
        }
        Ok(())
    }

    /// Snapshot of everything the UI shows (`get_app_state`).
    pub fn app_state(&self) -> AppState {
        AppState {
            version: self.app_version.clone(),
            platform: platform_name().to_string(),
            settings: self.settings(),
            engine: self.engine_status.read().clone(),
            active_profile_id: self.active_profile.read().clone(),
            profile_auto: self.profile_auto.load(Ordering::SeqCst),
            deck: self.deck_info(),
            library_version: self.library.version(),
            data_dir: self.data_dir.display().to_string(),
        }
    }

    /// Schedule an `app://state` event (coalesced).
    pub fn emit_state(&self) {
        self.signals.state.notify_one();
    }

    /// Show a toast.
    pub fn toast(&self, level: ToastLevel, message: impl Into<String>) {
        let toast = Toast { level, message: message.into() };
        match level {
            ToastLevel::Error | ToastLevel::Warning => tracing::warn!("toast: {}", toast.message),
            _ => tracing::info!("toast: {}", toast.message),
        }
        emit(&*self.sink, EV_TOAST, &toast);
    }

    /// Whether [`AppCore::shutdown`] has started.
    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst)
    }

    /// Stop everything for app exit: macros, auto-PTT, hotkeys, engine, pending settings and the
    /// deck server (bounded wait). Idempotent; must not be called from an async context.
    pub fn shutdown(&self) {
        if self.shutting_down.swap(true, Ordering::SeqCst) {
            return;
        }
        tracing::info!("shutting down");
        self.macros.cancel_all();
        self.release_auto_ptt();
        self.hotkeys.shutdown();
        self.engine.stop();
        if let Err(e) = self.flush_settings() {
            tracing::error!("could not save settings on exit: {e}");
        }
        let server = self.deck.server.write().take();
        if let Some(server) = server {
            let done = self.rt.block_on(async move {
                tokio::time::timeout(Duration::from_secs(2), server.shutdown()).await.is_ok()
            });
            if !done {
                tracing::warn!("deck server did not shut down in time");
            }
        }
    }
}

/// `windows` | `macos` | `linux` (`AppState::platform`).
pub fn platform_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// Unix time in ms.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
