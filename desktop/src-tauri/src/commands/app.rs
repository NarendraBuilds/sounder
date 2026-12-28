//! App state and settings commands.

use sounder_model::{AppState, Settings};

use super::{CmdResult, Core, blocking};

/// `get_app_state`.
#[tauri::command]
pub async fn get_app_state(core: Core<'_>) -> CmdResult<AppState> {
    blocking(&core, |c| Ok(c.app_state())).await
}

/// `update_settings`: replace the settings document and apply it live.
#[tauri::command]
pub async fn update_settings(core: Core<'_>, settings: Settings) -> CmdResult<AppState> {
    blocking(&core, move |c| Ok(c.update_settings(settings))).await
}
