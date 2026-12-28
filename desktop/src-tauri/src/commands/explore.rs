//! Explore and import commands (feeds, Freesound, URL import, tools, transcription).

use sounder_model::{
    Clip, ExploreFeed, FreesoundHit, FreesoundPage, ImportOptions, ImportResult, ToolStatus, UrlInspection, ValorantAgent,
};

use super::{CmdResult, Core, clamp_number, message};

/// Highest Freesound result page we ask for.
pub const MAX_FREESOUND_PAGE: u32 = 10_000;

/// `get_explore_feed`.
#[tauri::command]
pub async fn get_explore_feed(core: Core<'_>, refresh: bool) -> CmdResult<ExploreFeed> {
    core.explore_feed(refresh).await.map_err(message)
}

/// `get_valorant_agents`.
#[tauri::command]
pub async fn get_valorant_agents(core: Core<'_>) -> CmdResult<Vec<ValorantAgent>> {
    core.valorant_agents().await.map_err(message)
}

/// `freesound_search` (needs the API key in settings).
#[tauri::command]
pub async fn freesound_search(core: Core<'_>, query: String, page: f64) -> CmdResult<FreesoundPage> {
    let page = clamp_number(page, 1, MAX_FREESOUND_PAGE);
    core.freesound_search(&query, page).await.map_err(message)
}

/// `import_freesound`.
#[tauri::command]
pub async fn import_freesound(core: Core<'_>, hit: FreesoundHit, options: ImportOptions) -> CmdResult<ImportResult> {
    core.import_freesound(hit, options).await.map_err(message)
}

/// `inspect_url`.
#[tauri::command]
pub async fn inspect_url(core: Core<'_>, url: String) -> CmdResult<UrlInspection> {
    core.inspect_url(&url).await.map_err(message)
}

/// `import_url`: download + import, emitting `app://import-progress`.
#[tauri::command]
pub async fn import_url(core: Core<'_>, url: String, options: ImportOptions) -> CmdResult<ImportResult> {
    core.import_url(url, options).await.map_err(message)
}

/// `get_tool_status`.
#[tauri::command]
pub async fn get_tool_status(core: Core<'_>) -> CmdResult<ToolStatus> {
    core.tool_status().await.map_err(message)
}

/// `install_ytdlp`.
#[tauri::command]
pub async fn install_ytdlp(core: Core<'_>) -> CmdResult<ToolStatus> {
    core.install_ytdlp().await.map_err(message)
}

/// `transcribe_clip`: run whisper.cpp and store the transcript.
#[tauri::command]
pub async fn transcribe_clip(core: Core<'_>, clip_id: String) -> CmdResult<Clip> {
    core.transcribe_clip(&clip_id).await.map_err(message)
}
