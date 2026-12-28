//! Voice preset commands.

use sounder_model::{ChainSpec, Preset};

use super::{CmdResult, Core, blocking};

/// `list_presets`: built-in and user presets.
#[tauri::command]
pub async fn list_presets(core: Core<'_>) -> CmdResult<Vec<Preset>> {
    blocking(&core, |c| Ok(c.library().presets()?)).await
}

/// `set_active_preset`.
#[tauri::command]
pub async fn set_active_preset(core: Core<'_>, preset_id: String) -> CmdResult<()> {
    blocking(&core, move |c| c.set_active_preset(&preset_id)).await
}

/// `save_preset`: create (empty id) or update a user preset.
#[tauri::command]
pub async fn save_preset(core: Core<'_>, preset: Preset) -> CmdResult<Preset> {
    blocking(&core, move |c| c.save_preset(preset)).await
}

/// `delete_preset`.
#[tauri::command]
pub async fn delete_preset(core: Core<'_>, preset_id: String) -> CmdResult<()> {
    blocking(&core, move |c| c.delete_preset(&preset_id)).await
}

/// `audition_chain`: live-apply an unsaved chain (`null` reverts). Returns its latency (ms).
#[tauri::command]
pub async fn audition_chain(core: Core<'_>, chain: Option<ChainSpec>) -> CmdResult<f32> {
    blocking(&core, move |c| c.audition_chain(chain)).await
}
