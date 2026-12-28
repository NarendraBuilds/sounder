//! Collection commands.

use sounder_model::{ClipId, Collection};

use super::{CmdResult, Core, blocking};

/// `list_collections`.
#[tauri::command]
pub async fn list_collections(core: Core<'_>) -> CmdResult<Vec<Collection>> {
    blocking(&core, |c| Ok(c.library().collections()?)).await
}

/// `save_collection`: create (empty id) or update.
#[tauri::command]
pub async fn save_collection(core: Core<'_>, collection: Collection) -> CmdResult<Collection> {
    blocking(&core, move |c| Ok(c.library().save_collection(&collection)?)).await
}

/// `delete_collection`.
#[tauri::command]
pub async fn delete_collection(core: Core<'_>, collection_id: String) -> CmdResult<()> {
    blocking(&core, move |c| Ok(c.library().delete_collection(&collection_id)?)).await
}

/// `add_to_collection`.
#[tauri::command]
pub async fn add_to_collection(core: Core<'_>, collection_id: String, clip_ids: Vec<ClipId>) -> CmdResult<Collection> {
    blocking(&core, move |c| Ok(c.library().add_to_collection(&collection_id, &clip_ids)?)).await
}

/// `remove_from_collection`.
#[tauri::command]
pub async fn remove_from_collection(
    core: Core<'_>,
    collection_id: String,
    clip_ids: Vec<ClipId>,
) -> CmdResult<Collection> {
    blocking(&core, move |c| Ok(c.library().remove_from_collection(&collection_id, &clip_ids)?)).await
}
