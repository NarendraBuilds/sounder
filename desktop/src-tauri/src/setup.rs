//! App startup: open the library, build the engine/content/hotkey services and the core, add
//! the tray, then start audio and the background work without blocking the window.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use sounder_content::{ContentConfig, ContentService};
use sounder_engine::{Engine, EngineConfig};
use sounder_library::Library;
use sounder_model::{Settings, ToastLevel};
use tauri::{App, AppHandle, Manager, Window, WindowEvent, Wry};

use crate::app_core::{AppCore, CoreParts};
use crate::events::{TauriSink, UiSink};
use crate::hotkeys::HotkeyService;
use crate::hotkeys::accel;
use crate::hotkeys::registrar::Registrar;
use crate::hotkeys::tauri_backend::TauriShortcutBackend;
use crate::platform::NativePlatform;
use crate::settings_apply::sanitize;
use crate::{logging, pumps, tray};

/// Label of the main window (`tauri.conf.json`).
pub const MAIN_WINDOW: &str = "main";
/// File whose absence marks the first run (the starter pack is installed then).
pub const SETTINGS_FILE: &str = "settings.json";

/// The HTTP user agent for feeds, Freesound, the Valorant Wiki and downloads: the app, its
/// version and where to reach its maintainers (API etiquette of Fandom/MediaWiki).
pub fn user_agent() -> String {
    format!("Sounder/{} (+https://github.com/NarendraBuilds/sounder; soundboard voice-line browser)", env!("CARGO_PKG_VERSION"))
}

/// Engine configuration for `settings` (polyphony from the playback settings, at least 1).
pub fn engine_config(settings: &Settings) -> EngineConfig {
    EngineConfig { max_polyphony: (settings.playback.max_polyphony.max(1)) as usize, ..EngineConfig::default() }
}

/// Content service configuration rooted at `data_dir`.
///
/// Shipped builds have no remote feed: the source registry (and so its `enabled` kill-switch,
/// e.g. for `valorant-wiki`) is the copy bundled with the release, and changing it needs an app
/// update.
pub fn content_config(data_dir: &Path) -> ContentConfig {
    ContentConfig {
        cache_dir: data_dir.join("cache"),
        tools_dir: data_dir.join("tools"),
        remote_feed_url: None,
        user_agent: user_agent(),
    }
}

/// Whether `data_dir` has never been used by Sounder (no settings document yet).
pub fn is_first_run(data_dir: &Path) -> bool {
    !data_dir.join(SETTINGS_FILE).exists()
}

/// Tauri `setup` hook.
pub fn setup(app: &mut App<Wry>) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle().clone();
    let data_dir: PathBuf = app.path().app_data_dir()?;
    std::fs::create_dir_all(&data_dir)?;
    logging::init(&data_dir);

    let library = Library::open(&data_dir).map_err(|e| {
        tracing::error!("could not open the library in {}: {e}", data_dir.display());
        format!("Could not open the Sounder library in {}: {e}", data_dir.display())
    })?;
    let first_run = is_first_run(library.root());
    let settings = sanitize(library.load_settings());
    let start_minimized = settings.ui.start_minimized;

    let engine = Engine::new(engine_config(&settings));
    let content = ContentService::new(content_config(&data_dir)).map(Arc::new).map_err(|e| {
        tracing::warn!("content service unavailable: {e}");
        format!("Explore is unavailable: {e}")
    });

    let sink = Arc::new(TauriSink::new(handle.clone()));
    let rt = tauri::async_runtime::handle().inner().clone();
    let hotkeys = HotkeyService::new(Arc::new(NativePlatform), rt.clone(), accel::is_mac());
    match Registrar::spawn(Box::new(TauriShortcutBackend::new(handle.clone(), hotkeys.input_sender()))) {
        Ok(registrar) => hotkeys.set_registrar(registrar),
        Err(e) => tracing::error!("could not start the hotkey registrar: {e}"),
    }

    let ui_sink: Arc<dyn UiSink> = sink.clone();
    let fx_enabled = settings.voice.fx_enabled;
    let core = AppCore::new(CoreParts {
        engine,
        library,
        content,
        data_dir,
        sink: ui_sink,
        platform: Arc::new(NativePlatform),
        hotkeys,
        rt,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        settings,
    });
    app.manage(core.clone());

    if let Err(e) = tray::build_tray(&handle, &sink, fx_enabled) {
        tracing::warn!("could not create the tray icon: {e}");
    }
    if let Some(window) = handle.get_webview_window(MAIN_WINDOW) {
        let shown = if start_minimized { window.hide() } else { window.show() };
        if let Err(e) = shown {
            tracing::warn!("could not set the initial window visibility: {e}");
        }
    }

    tauri::async_runtime::spawn(startup(core, first_run));
    Ok(())
}

/// Everything that may take a while: open the audio devices, first-run content, hotkeys,
/// pumps, the deck server and the Valorant agent list.
async fn startup(core: Arc<AppCore>, first_run: bool) {
    let blocking = core.run_blocking(move |c| {
        let status = c.start_engine();
        if let Some(error) = status.last_error.as_deref() {
            tracing::warn!("audio engine did not start: {error}");
        }
        if first_run {
            match c.library().install_starter_pack() {
                Ok(n) => tracing::info!("installed {n} starter clips"),
                Err(e) => c.toast(ToastLevel::Warning, format!("Could not install the starter sounds: {e}")),
            }
            if let Err(e) = c.library().save_settings(&c.settings()) {
                tracing::warn!("could not write the initial settings: {e}");
            }
        }
        c.start_background();
        c.refresh_hotkeys();
        c.evaluate_profile(c.platform().foreground_process());
    });
    if let Err(e) = blocking.await {
        tracing::error!("startup failed: {e}");
        return;
    }
    if core.is_shutting_down() {
        return;
    }
    let _pumps = pumps::spawn_pumps(&core);
    core.deck_reconcile().await;
    core.spawn_agent_refresh();
    core.emit_state();
}

/// Tauri window event hook: closing the main window hides it to the tray when enabled.
pub fn on_window_event(window: &Window<Wry>, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else { return };
    if window.label() != MAIN_WINDOW {
        return;
    }
    let core = window.app_handle().try_state::<Arc<AppCore>>().map(|c| c.inner().clone());
    if core.as_ref().is_some_and(|c| c.settings().ui.close_to_tray) {
        api.prevent_close();
        // A hidden window keeps the React tree (and an open preset editor) mounted: stop the
        // audition so the tray's "FX off" stays true. The editor resumes it when shown again.
        if let Some(core) = &core {
            core.end_audition();
        }
        if let Err(e) = window.hide() {
            tracing::warn!("could not hide the window: {e}");
        }
    }
}

/// Second launch: focus the running instance instead.
pub fn on_second_instance(app: &AppHandle<Wry>) {
    tray::show_main(app);
}

/// Exit: stop audio, hotkeys and the deck server, and flush settings.
pub fn on_exit(app: &AppHandle<Wry>) {
    if let Some(core) = app.try_state::<Arc<AppCore>>() {
        core.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_run_is_detected_by_the_settings_file() {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        assert!(is_first_run(dir.path()));
        std::fs::write(dir.path().join(SETTINGS_FILE), "{}").unwrap_or_else(|e| panic!("{e}"));
        assert!(!is_first_run(dir.path()));
    }

    #[test]
    fn configs_follow_settings_and_data_dir() {
        let mut settings = Settings::default();
        settings.playback.max_polyphony = 0;
        assert_eq!(engine_config(&settings).max_polyphony, 1);
        settings.playback.max_polyphony = 12;
        let cfg = engine_config(&settings);
        assert_eq!(cfg.max_polyphony, 12);
        assert_eq!(cfg.sample_rate, EngineConfig::default().sample_rate);

        let content = content_config(Path::new("/data"));
        assert_eq!(content.cache_dir, Path::new("/data").join("cache"));
        assert_eq!(content.tools_dir, Path::new("/data").join("tools"));
        assert!(content.remote_feed_url.is_none());
        assert!(content.user_agent.starts_with("Sounder/"));
        assert!(content.user_agent.contains("(+https://github.com/NarendraBuilds/sounder"), "{}", content.user_agent);
    }
}
