//! Hotkey and macro commands.

use sounder_model::{Hotkey, HotkeyConflict};

use super::{CmdResult, Core, blocking, message};

/// `list_hotkeys`.
#[tauri::command]
pub async fn list_hotkeys(core: Core<'_>) -> CmdResult<Vec<Hotkey>> {
    blocking(&core, |c| Ok(c.library().hotkeys()?)).await
}

/// `save_hotkey`: create (empty id) or update; rejects when the OS refuses the shortcut.
#[tauri::command]
pub async fn save_hotkey(core: Core<'_>, hotkey: Hotkey) -> CmdResult<Hotkey> {
    core.save_hotkey(hotkey).await.map_err(message)
}

/// `delete_hotkey`.
#[tauri::command]
pub async fn delete_hotkey(core: Core<'_>, hotkey_id: String) -> CmdResult<()> {
    blocking(&core, move |c| c.delete_hotkey(&hotkey_id)).await
}

/// `check_hotkey_conflicts`.
#[tauri::command]
pub async fn check_hotkey_conflicts(core: Core<'_>, hotkey: Hotkey) -> CmdResult<Vec<HotkeyConflict>> {
    core.check_hotkey_conflicts(hotkey).await.map_err(message)
}

/// `set_hotkeys_suspended`: while the UI records a shortcut.
#[tauri::command]
pub async fn set_hotkeys_suspended(core: Core<'_>, suspended: bool) -> CmdResult<()> {
    core.set_hotkeys_suspended(suspended);
    Ok(())
}
