//! Audio engine commands.

use sounder_engine::VolumeTarget;
use sounder_model::{AudioDevices, EngineStatus};

use super::{CmdResult, Core, blocking};
use crate::app_core::CoreError;

/// `list_audio_devices`.
#[tauri::command]
pub async fn list_audio_devices(core: Core<'_>) -> CmdResult<AudioDevices> {
    blocking(&core, |c| Ok(c.list_devices())).await
}

/// `restart_audio`: reopen the devices; failures are reported in the status.
#[tauri::command]
pub async fn restart_audio(core: Core<'_>) -> CmdResult<EngineStatus> {
    blocking(&core, |c| Ok(c.restart_audio())).await
}

/// `set_fx_enabled`.
#[tauri::command]
pub async fn set_fx_enabled(core: Core<'_>, enabled: bool) -> CmdResult<()> {
    blocking(&core, move |c| {
        c.set_fx_enabled(enabled);
        Ok(())
    })
    .await
}

/// `set_mic_muted`.
#[tauri::command]
pub async fn set_mic_muted(core: Core<'_>, muted: bool) -> CmdResult<()> {
    blocking(&core, move |c| {
        c.set_mic_muted(muted);
        Ok(())
    })
    .await
}

/// `set_volume` (dB, clamped).
#[tauri::command]
pub async fn set_volume(core: Core<'_>, target: VolumeTarget, db: f32) -> CmdResult<()> {
    blocking(&core, move |c| {
        c.set_volume(target, db);
        Ok(())
    })
    .await
}

/// `set_ptt`: the UI push-to-talk button.
#[tauri::command]
pub async fn set_ptt(core: Core<'_>, held: bool) -> CmdResult<()> {
    core.set_ptt(held);
    Ok(())
}

/// `set_ab_bypass`: hold to hear the dry voice.
#[tauri::command]
pub async fn set_ab_bypass(core: Core<'_>, held: bool) -> CmdResult<()> {
    core.set_ab_bypass(held);
    Ok(())
}

/// `open_sound_settings`: the OS sound control panel.
#[tauri::command]
pub async fn open_sound_settings(core: Core<'_>) -> CmdResult<()> {
    blocking(&core, |c| {
        c.platform()
            .open_sound_settings()
            .map_err(|e| CoreError::Failed(format!("Could not open the sound settings: {e}")))
    })
    .await
}
