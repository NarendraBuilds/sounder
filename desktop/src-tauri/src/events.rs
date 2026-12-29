//! Events pushed to the UI (`Events` in `desktop/src/lib/api.ts`) and the sink abstraction the
//! app core emits through (the Tauri app handle in production, a recorder in tests).

use std::sync::OnceLock;

use serde::Serialize;
use tauri::menu::CheckMenuItem;
use tauri::{AppHandle, Emitter, Manager, Wry};

/// Full app state after settings/profile/engine/deck changes (`AppState`).
pub const EV_STATE: &str = "app://state";
/// Live meters, ~20 Hz while the window is visible (`Meters`).
pub const EV_METERS: &str = "app://meters";
/// Clip playback progress (`PlaybackEvent`).
pub const EV_PLAYBACK: &str = "app://playback";
/// Library content changed (`{ version }`).
pub const EV_LIBRARY_CHANGED: &str = "app://library-changed";
/// User-visible notification (`Toast`).
pub const EV_TOAST: &str = "app://toast";
/// Import pipeline progress (`ImportProgress`).
pub const EV_IMPORT_PROGRESS: &str = "app://import-progress";
/// Audio devices were added or removed (`AudioDevices`).
pub const EV_DEVICES: &str = "app://devices";

/// App update download/install progress (`UpdateProgress`).
pub const EV_UPDATE: &str = "app://update";
/// One line of an `import_voice_lines` call finished (`VoiceLineProgress`).
pub const EV_VOICE_LINE_IMPORT: &str = "app://voice-line-import";

/// Every event name, for contract tests.
pub const ALL_EVENTS: &[&str] = &[
    EV_STATE,
    EV_METERS,
    EV_PLAYBACK,
    EV_LIBRARY_CHANGED,
    EV_TOAST,
    EV_IMPORT_PROGRESS,
    EV_DEVICES,
    EV_UPDATE,
    EV_VOICE_LINE_IMPORT,
];

/// Payload of [`EV_LIBRARY_CHANGED`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LibraryChanged {
    /// Library version after the change.
    pub version: u64,
}

/// Where the core sends UI events.
pub trait UiSink: Send + Sync + 'static {
    /// Emit `event` with an already-serialized payload. Must not block.
    fn emit_json(&self, event: &str, payload: serde_json::Value);
    /// Whether the main window is visible (meters are only sent while it is).
    fn window_visible(&self) -> bool;
    /// Voice FX was toggled (keeps the tray check item in sync).
    fn fx_changed(&self, _enabled: bool) {}
}

/// Serialize and emit `payload`. Serialization failures are logged, never propagated.
pub fn emit<T: Serialize + ?Sized>(sink: &dyn UiSink, event: &str, payload: &T) {
    match serde_json::to_value(payload) {
        Ok(v) => sink.emit_json(event, v),
        Err(e) => tracing::warn!("could not serialize {event} payload: {e}"),
    }
}

/// Production sink backed by the Tauri app handle.
pub struct TauriSink {
    app: AppHandle<Wry>,
    fx_item: OnceLock<CheckMenuItem<Wry>>,
}

impl TauriSink {
    /// Create a sink for `app`.
    pub fn new(app: AppHandle<Wry>) -> Self {
        Self { app, fx_item: OnceLock::new() }
    }

    /// Attach the tray's "Voice FX" check item (set once, after the tray is built).
    pub fn set_fx_item(&self, item: CheckMenuItem<Wry>) {
        let _ = self.fx_item.set(item);
    }
}

impl UiSink for TauriSink {
    fn emit_json(&self, event: &str, payload: serde_json::Value) {
        if let Err(e) = self.app.emit(event, payload) {
            tracing::debug!("emit {event} failed: {e}");
        }
    }

    fn window_visible(&self) -> bool {
        self.app
            .get_webview_window("main")
            .is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
    }

    fn fx_changed(&self, enabled: bool) {
        if let Some(item) = self.fx_item.get() {
            let item = item.clone();
            // Menu updates must happen on the main thread; never wait for it.
            let _ = self.app.run_on_main_thread(move || {
                let _ = item.set_checked(enabled);
            });
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use parking_lot::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Records every emitted event.
    #[derive(Default)]
    pub(crate) struct RecordingSink {
        pub events: Mutex<Vec<(String, serde_json::Value)>>,
        pub visible: AtomicBool,
        pub fx: Mutex<Vec<bool>>,
    }

    impl RecordingSink {
        pub(crate) fn named(&self, name: &str) -> Vec<serde_json::Value> {
            self.events.lock().iter().filter(|(n, _)| n == name).map(|(_, v)| v.clone()).collect()
        }

        pub(crate) fn toasts(&self) -> Vec<String> {
            self.named(EV_TOAST)
                .into_iter()
                .filter_map(|v| v.get("message").and_then(|m| m.as_str()).map(str::to_string))
                .collect()
        }

        pub(crate) fn clear(&self) {
            self.events.lock().clear();
        }
    }

    impl UiSink for RecordingSink {
        fn emit_json(&self, event: &str, payload: serde_json::Value) {
            self.events.lock().push((event.to_string(), payload));
        }
        fn window_visible(&self) -> bool {
            self.visible.load(Ordering::SeqCst)
        }
        fn fx_changed(&self, enabled: bool) {
            self.fx.lock().push(enabled);
        }
    }

    /// Keys of a TypeScript interface body in `api.ts` (`"name": ...;` or `name: ...;`).
    pub(crate) fn interface_keys(source: &str, interface: &str) -> Vec<String> {
        let header = format!("export interface {interface} {{");
        let Some(start) = source.find(&header) else { return Vec::new() };
        let body = &source[start + header.len()..];
        let mut keys = Vec::new();
        let mut depth = 0i32;
        for line in body.lines() {
            let trimmed = line.trim();
            if depth == 0 {
                if trimmed.starts_with('}') {
                    break;
                }
                let key = if let Some(rest) = trimmed.strip_prefix('"') {
                    rest.split_once('"').map(|(k, _)| k)
                } else if trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*') {
                    None
                } else {
                    trimmed.split_once(':').map(|(k, _)| k.trim())
                };
                if let Some(key) = key
                    && !key.is_empty()
                    && key.chars().all(|c| c.is_ascii_alphanumeric() || "_:/-".contains(c))
                {
                    keys.push(key.to_string());
                }
            }
            depth += trimmed.matches('{').count() as i32 - trimmed.matches('}').count() as i32;
        }
        keys
    }

    pub(crate) fn api_ts() -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/lib/api.ts");
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
    }

    #[test]
    fn event_names_match_api_ts() {
        let mut expected = interface_keys(&api_ts(), "Events");
        expected.sort();
        let mut ours: Vec<String> = ALL_EVENTS.iter().map(|s| s.to_string()).collect();
        ours.sort();
        assert_eq!(ours, expected);
    }

    #[test]
    fn interface_parser_handles_nested_braces() {
        let src = "export interface X {\n  a: { args: {}; result: B };\n  /** doc */\n  \"b://c\": T;\n}\n";
        assert_eq!(interface_keys(src, "X"), vec!["a".to_string(), "b://c".to_string()]);
    }

    #[test]
    fn emit_serializes_payload() {
        let sink = RecordingSink::default();
        emit(&sink, EV_LIBRARY_CHANGED, &LibraryChanged { version: 7 });
        assert_eq!(sink.named(EV_LIBRARY_CHANGED), vec![serde_json::json!({"version": 7})]);
    }
}
