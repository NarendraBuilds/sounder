//! Playback commands.

use std::time::Instant;

use sounder_model::PlayOutcome;

use super::{CmdResult, Core, blocking};
use crate::playback::Origin;

/// `play_clip`: through the virtual mic (+ monitor), subject to the spam guard.
#[tauri::command]
pub async fn play_clip(core: Core<'_>, clip_id: String) -> CmdResult<PlayOutcome> {
    // Time the press on arrival: a quick release may be handled before the blocking task runs.
    let pressed_at = Instant::now();
    blocking(&core, move |c| c.play_at(&clip_id, Origin::Ui, pressed_at)).await
}

/// `release_clip`: pointer/key released (stops hold-to-play clips).
#[tauri::command]
pub async fn release_clip(core: Core<'_>, clip_id: String) -> CmdResult<()> {
    core.release_clip(&clip_id);
    Ok(())
}

/// `preview_clip`: monitor only, never rate-limited.
#[tauri::command]
pub async fn preview_clip(core: Core<'_>, clip_id: String) -> CmdResult<()> {
    blocking(&core, move |c| c.preview_clip(&clip_id)).await
}

/// `stop_clip`.
#[tauri::command]
pub async fn stop_clip(core: Core<'_>, clip_id: String) -> CmdResult<()> {
    core.stop_clip(&clip_id);
    Ok(())
}

/// `stop_all`.
#[tauri::command]
pub async fn stop_all(core: Core<'_>) -> CmdResult<()> {
    core.stop_all();
    Ok(())
}

/// `panic`.
#[tauri::command]
pub async fn panic(core: Core<'_>) -> CmdResult<()> {
    blocking(&core, |c| {
        c.panic();
        Ok(())
    })
    .await
}
