//! Clip library commands.

use std::path::PathBuf;

use sounder_model::{Clip, ClipId, ClipPage, ClipPatch, ClipQuery, FacetDef, ImportOptions, ImportResult};

use super::{CmdResult, Core, blocking, clamp_number, message};
use crate::app_core::CoreError;

/// Most waveform points a caller may ask for.
pub const MAX_WAVEFORM_BUCKETS: u32 = 4096;

/// `get_taxonomy`: facet definitions (with the known Valorant agents).
#[tauri::command]
pub async fn get_taxonomy(core: Core<'_>) -> CmdResult<Vec<FacetDef>> {
    Ok(core.taxonomy())
}

/// `query_clips`.
#[tauri::command]
pub async fn query_clips(core: Core<'_>, query: ClipQuery) -> CmdResult<ClipPage> {
    blocking(&core, move |c| c.query_clips(query)).await
}

/// `get_clip` (rejects when the clip does not exist).
#[tauri::command]
pub async fn get_clip(core: Core<'_>, clip_id: String) -> CmdResult<Clip> {
    blocking(&core, move |c| c.library().get_clip(&clip_id)?.ok_or_else(|| CoreError::NotFound("Clip not found".into())))
        .await
}

/// `update_clip`.
#[tauri::command]
pub async fn update_clip(core: Core<'_>, clip_id: String, patch: ClipPatch) -> CmdResult<Clip> {
    blocking(&core, move |c| Ok(c.library().update_clip(&clip_id, &patch)?)).await
}

/// `delete_clips` (stops them first).
#[tauri::command]
pub async fn delete_clips(core: Core<'_>, clip_ids: Vec<ClipId>) -> CmdResult<()> {
    blocking(&core, move |c| c.delete_clips(&clip_ids)).await
}

/// `toggle_favorite`.
#[tauri::command]
pub async fn toggle_favorite(core: Core<'_>, clip_id: String) -> CmdResult<Clip> {
    blocking(&core, move |c| Ok(c.library().toggle_favorite(&clip_id)?)).await
}

/// `reorder_favorites`.
#[tauri::command]
pub async fn reorder_favorites(core: Core<'_>, clip_ids: Vec<ClipId>) -> CmdResult<()> {
    blocking(&core, move |c| Ok(c.library().reorder_favorites(&clip_ids)?)).await
}

/// `import_files`: local files from the file dialog or drag & drop.
#[tauri::command]
pub async fn import_files(core: Core<'_>, paths: Vec<String>, options: ImportOptions) -> CmdResult<Vec<ImportResult>> {
    core.import_files(paths, options).await.map_err(message)
}

/// `get_waveform`: `buckets` peaks in 0..1.
#[tauri::command]
pub async fn get_waveform(core: Core<'_>, clip_id: String, buckets: f64) -> CmdResult<Vec<f32>> {
    let buckets = clamp_number(buckets, 1, MAX_WAVEFORM_BUCKETS) as usize;
    blocking(&core, move |c| Ok(c.library().waveform(&clip_id, buckets)?)).await
}

/// `export_pack`: write the clips to a `.sounderpack` file.
#[tauri::command]
pub async fn export_pack(core: Core<'_>, clip_ids: Vec<ClipId>, path: String) -> CmdResult<()> {
    let path = PathBuf::from(path);
    blocking(&core, move |c| Ok(c.library().export_pack(&clip_ids, &path)?)).await
}

/// `import_pack`.
#[tauri::command]
pub async fn import_pack(core: Core<'_>, path: String) -> CmdResult<Vec<ImportResult>> {
    let path = PathBuf::from(path);
    blocking(&core, move |c| Ok(c.library().import_pack(&path)?)).await
}
