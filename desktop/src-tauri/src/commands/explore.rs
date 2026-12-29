//! Explore and import commands (feeds, Freesound, URL import, Valorant Wiki voice lines, tools,
//! transcription).

use sounder_model::{
    AgentVoiceLines, Clip, ExploreFeed, FreesoundHit, FreesoundPage, ImportOptions, ImportResult, ToolStatus, UrlInspection,
    ValorantAgent, VoiceLineImportSummary,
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

/// `get_agent_voice_lines`: an agent's Valorant Wiki voice lines with their library state.
#[tauri::command]
pub async fn get_agent_voice_lines(core: Core<'_>, agent_id: String, refresh: bool) -> CmdResult<AgentVoiceLines> {
    core.agent_voice_lines(&agent_id, refresh).await.map_err(message)
}

/// `preview_voice_line`: the line's audio bytes (an `ArrayBuffer` in the UI, played from a blob URL).
#[tauri::command]
pub async fn preview_voice_line(core: Core<'_>, agent_id: String, line_id: String) -> CmdResult<tauri::ipc::Response> {
    let bytes = core.voice_line_audio(&agent_id, &line_id).await.map_err(message)?;
    Ok(tauri::ipc::Response::new(bytes))
}

/// `import_voice_lines`: download + import, emitting `app://voice-line-import` per line.
#[tauri::command]
pub async fn import_voice_lines(core: Core<'_>, agent_id: String, line_ids: Vec<String>) -> CmdResult<VoiceLineImportSummary> {
    core.import_voice_lines(&agent_id, line_ids).await.map_err(message)
}

/// `cancel_voice_line_import`: stop running voice-line imports.
#[tauri::command]
pub async fn cancel_voice_line_import(core: Core<'_>) -> CmdResult<()> {
    core.cancel_voice_line_import();
    Ok(())
}
