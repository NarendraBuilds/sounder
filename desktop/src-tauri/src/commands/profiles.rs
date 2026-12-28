//! Game profile commands.

use sounder_model::{AppState, Profile};

use super::{CmdResult, Core, blocking};

/// `list_profiles`.
#[tauri::command]
pub async fn list_profiles(core: Core<'_>) -> CmdResult<Vec<Profile>> {
    blocking(&core, |c| Ok(c.library().profiles()?)).await
}

/// `save_profile`.
#[tauri::command]
pub async fn save_profile(core: Core<'_>, profile: Profile) -> CmdResult<Profile> {
    blocking(&core, move |c| c.save_profile(profile)).await
}

/// `delete_profile`.
#[tauri::command]
pub async fn delete_profile(core: Core<'_>, profile_id: String) -> CmdResult<()> {
    blocking(&core, move |c| c.delete_profile(&profile_id)).await
}

/// `pin_profile` (`null` = auto-detect from the foreground app).
#[tauri::command]
pub async fn pin_profile(core: Core<'_>, profile_id: Option<String>) -> CmdResult<AppState> {
    blocking(&core, move |c| c.pin_profile(profile_id)).await
}
