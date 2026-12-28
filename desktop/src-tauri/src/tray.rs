//! System tray: show the window, toggle voice FX, stop sounds, panic, quit (PRD FR-1.7).

use std::sync::Arc;

use tauri::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

use crate::app_core::AppCore;
use crate::events::TauriSink;

/// Tray icon id.
pub const TRAY_ID: &str = "sounder-tray";
/// Menu item ids.
pub const ITEM_SHOW: &str = "show";
/// "Voice FX" check item.
pub const ITEM_FX: &str = "fx";
/// "Stop all sounds".
pub const ITEM_STOP_ALL: &str = "stop_all";
/// "Panic".
pub const ITEM_PANIC: &str = "panic";
/// "Quit Sounder".
pub const ITEM_QUIT: &str = "quit";

/// What a tray menu click does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    /// Bring the main window to the front.
    Show,
    /// Toggle voice effects.
    ToggleFx,
    /// Stop every clip.
    StopAll,
    /// Panic button.
    Panic,
    /// Exit the app.
    Quit,
}

/// Map a menu item id to its action.
pub fn action_for(id: &str) -> Option<TrayAction> {
    match id {
        ITEM_SHOW => Some(TrayAction::Show),
        ITEM_FX => Some(TrayAction::ToggleFx),
        ITEM_STOP_ALL => Some(TrayAction::StopAll),
        ITEM_PANIC => Some(TrayAction::Panic),
        ITEM_QUIT => Some(TrayAction::Quit),
        _ => None,
    }
}

/// Show, unminimize and focus the main window.
pub fn show_main(app: &AppHandle<Wry>) {
    let Some(window) = app.get_webview_window("main") else { return };
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
}

fn on_menu(app: &AppHandle<Wry>, event: MenuEvent) {
    let Some(action) = action_for(event.id().as_ref()) else { return };
    match action {
        TrayAction::Show => show_main(app),
        TrayAction::Quit => app.exit(0),
        TrayAction::ToggleFx | TrayAction::StopAll | TrayAction::Panic => {
            let Some(core) = app.try_state::<Arc<AppCore>>().map(|s| s.inner().clone()) else { return };
            // Keep the main thread free: the core may touch the disk.
            tauri::async_runtime::spawn_blocking(move || match action {
                TrayAction::ToggleFx => core.toggle_fx(),
                TrayAction::StopAll => core.stop_all(),
                _ => core.panic(),
            });
        }
    }
}

fn on_tray_event(tray: &TrayIcon<Wry>, event: TrayIconEvent) {
    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
        show_main(tray.app_handle());
    }
}

/// Build the tray icon and hook its FX item to the sink.
pub fn build_tray(app: &AppHandle<Wry>, sink: &TauriSink, fx_enabled: bool) -> tauri::Result<TrayIcon<Wry>> {
    let show = MenuItem::with_id(app, ITEM_SHOW, "Show Sounder", true, None::<&str>)?;
    let fx = CheckMenuItem::with_id(app, ITEM_FX, "Voice FX", true, fx_enabled, None::<&str>)?;
    let stop_all = MenuItem::with_id(app, ITEM_STOP_ALL, "Stop all sounds", true, None::<&str>)?;
    let panic = MenuItem::with_id(app, ITEM_PANIC, "Panic", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, ITEM_QUIT, "Quit Sounder", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &fx, &stop_all, &panic, &separator, &quit])?;
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip("Sounder")
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu)
        .on_tray_icon_event(on_tray_event);
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    let tray = builder.build(app)?;
    sink.set_fx_item(fx);
    Ok(tray)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_ids_map_to_actions() {
        assert_eq!(action_for(ITEM_SHOW), Some(TrayAction::Show));
        assert_eq!(action_for(ITEM_FX), Some(TrayAction::ToggleFx));
        assert_eq!(action_for(ITEM_STOP_ALL), Some(TrayAction::StopAll));
        assert_eq!(action_for(ITEM_PANIC), Some(TrayAction::Panic));
        assert_eq!(action_for(ITEM_QUIT), Some(TrayAction::Quit));
        assert_eq!(action_for("other"), None);
    }
}
