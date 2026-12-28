//! Android deck commands.

use sounder_model::{DeckInfo, PairingInfo};

use super::{CmdResult, Core, blocking, message};

/// `get_deck_info`.
#[tauri::command]
pub async fn get_deck_info(core: Core<'_>) -> CmdResult<DeckInfo> {
    blocking(&core, |c| Ok(c.deck_info())).await
}

/// `begin_pairing`: opens a 5-minute window; starts the server if needed.
#[tauri::command]
pub async fn begin_pairing(core: Core<'_>) -> CmdResult<PairingInfo> {
    core.begin_pairing().await.map_err(message)
}

/// `cancel_pairing`.
#[tauri::command]
pub async fn cancel_pairing(core: Core<'_>) -> CmdResult<()> {
    core.cancel_pairing().await;
    Ok(())
}

/// `revoke_device`.
#[tauri::command]
pub async fn revoke_device(core: Core<'_>, device_id: String) -> CmdResult<()> {
    core.revoke_device(&device_id).await.map_err(message)
}
