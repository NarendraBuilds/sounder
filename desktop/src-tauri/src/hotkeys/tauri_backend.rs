//! [`ShortcutBackend`] backed by `tauri-plugin-global-shortcut`.
//!
//! The plugin runs every (un)registration on the main thread and blocks the caller until it is
//! done, so this backend must only be used from the registrar thread.

use tauri::{AppHandle, Wry};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tokio::sync::mpsc::UnboundedSender;

use super::HotkeyInput;
use super::registrar::ShortcutBackend;

/// Registers canonical accelerators with the OS and forwards their press/release events.
pub struct TauriShortcutBackend {
    app: AppHandle<Wry>,
    tx: UnboundedSender<HotkeyInput>,
}

impl TauriShortcutBackend {
    /// Create a backend that sends events to `tx`.
    pub fn new(app: AppHandle<Wry>, tx: UnboundedSender<HotkeyInput>) -> Self {
        Self { app, tx }
    }
}

impl ShortcutBackend for TauriShortcutBackend {
    fn register(&mut self, accel: &str) -> Result<(), String> {
        let tx = self.tx.clone();
        let name = accel.to_string();
        self.app
            .global_shortcut()
            .on_shortcut(accel, move |_app, _shortcut, event| {
                let pressed = event.state == ShortcutState::Pressed;
                let _ = tx.send(HotkeyInput::Key { accel: name.clone(), pressed });
            })
            .map_err(|e| e.to_string())
    }

    fn unregister(&mut self, accel: &str) -> Result<(), String> {
        self.app.global_shortcut().unregister(accel).map_err(|e| e.to_string())
    }
}
