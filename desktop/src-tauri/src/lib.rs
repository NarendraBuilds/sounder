//! Sounder desktop app glue (the Rust side of the Tauri app).
//!
//! The IPC contract (command names, argument names, return types, events) is defined by
//! `desktop/src/lib/api.ts`; every function there maps to a `#[tauri::command]` in [`commands`]
//! with the snake_case name and camelCase→snake_case arguments (Tauri's default conversion).
//!
//! * [`app_core`]: the core tying engine, library, content, deck server, hotkeys and profiles.
//! * [`setup`]: startup wiring; [`tray`]: the system tray; [`pumps`]: engine/meter/foreground
//!   threads; [`logging`]: log file + stderr.
//! * Pure logic lives in small modules ([`spam_guard`], [`playback`], [`profiles`],
//!   [`conflicts`], [`deck_sync`], [`settings_apply`], [`hotkeys`]).

pub mod app_core;
pub mod commands;
pub mod conflicts;
pub mod deck_sync;
pub mod events;
pub mod hotkeys;
pub mod logging;
pub mod platform;
pub mod playback;
pub mod profiles;
pub mod pumps;
pub mod settings_apply;
pub mod setup;
pub mod spam_guard;
pub mod tray;

use tauri::RunEvent;

/// Build and run the app (blocks until exit).
pub fn run() {
    let app = tauri::Builder::default()
        // Must be the first plugin: a second launch focuses this instance and exits.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| setup::on_second_instance(app)))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        // Only used from Rust (`commands::updates`); config in `tauri.conf.json` → `plugins.updater`.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(commands::handler())
        .setup(setup::setup)
        .on_window_event(setup::on_window_event)
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(e) => {
            eprintln!("Sounder could not start: {e}");
            tracing::error!("Sounder could not start: {e}");
            std::process::exit(1);
        }
    };
    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            setup::on_exit(handle);
        }
    });
}
