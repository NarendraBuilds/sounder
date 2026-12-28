//! Tauri commands: one `#[tauri::command]` per key of `Commands` in `desktop/src/lib/api.ts`
//! (snake_case names, camelCase arguments converted by Tauri, `null` results as `()`).
//!
//! Commands are thin: they run core methods on the blocking pool (the library touches the
//! disk) and turn errors into the message shown to the user.

pub mod app;
pub mod audio;
pub mod collections;
pub mod deck;
pub mod explore;
pub mod hotkeys;
pub mod library;
pub mod playback;
pub mod presets;
pub mod profiles;
pub mod updates;

use std::sync::Arc;

use tauri::State;

use crate::app_core::{AppCore, CoreError, CoreResult};

/// Result type of every command (`Err` rejects the UI promise with the message).
pub type CmdResult<T> = Result<T, String>;

/// The managed core.
pub type Core<'a> = State<'a, Arc<AppCore>>;

/// Run `f` on the blocking pool and flatten errors to their message.
pub(crate) async fn blocking<T, F>(core: &AppCore, f: F) -> CmdResult<T>
where
    T: Send + 'static,
    F: FnOnce(&AppCore) -> CoreResult<T> + Send + 'static,
{
    core.run_blocking(f).await.and_then(|r| r).map_err(|e| e.to_string())
}

/// Error message of a core error.
pub(crate) fn message(e: CoreError) -> String {
    e.to_string()
}

macro_rules! command_table {
    ($($module:ident :: $name:ident),* $(,)?) => {
        /// Every registered command name (contract-tested against `api.ts`).
        pub const COMMAND_NAMES: &[&str] = &[$(stringify!($name)),*];

        /// The invoke handler registering every command.
        pub fn handler() -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static {
            tauri::generate_handler![$($module::$name),*]
        }
    };
}

command_table! {
    app::get_app_state,
    app::update_settings,
    audio::list_audio_devices,
    audio::restart_audio,
    audio::set_fx_enabled,
    audio::set_mic_muted,
    audio::set_volume,
    audio::set_ptt,
    audio::set_ab_bypass,
    audio::open_sound_settings,
    presets::list_presets,
    presets::set_active_preset,
    presets::save_preset,
    presets::delete_preset,
    presets::audition_chain,
    library::get_taxonomy,
    library::query_clips,
    library::get_clip,
    library::update_clip,
    library::delete_clips,
    library::toggle_favorite,
    library::reorder_favorites,
    library::import_files,
    library::get_waveform,
    library::export_pack,
    library::import_pack,
    playback::play_clip,
    playback::release_clip,
    playback::preview_clip,
    playback::stop_clip,
    playback::stop_all,
    playback::panic,
    collections::list_collections,
    collections::save_collection,
    collections::delete_collection,
    collections::add_to_collection,
    collections::remove_from_collection,
    hotkeys::list_hotkeys,
    hotkeys::save_hotkey,
    hotkeys::delete_hotkey,
    hotkeys::check_hotkey_conflicts,
    hotkeys::set_hotkeys_suspended,
    profiles::list_profiles,
    profiles::save_profile,
    profiles::delete_profile,
    profiles::pin_profile,
    deck::get_deck_info,
    deck::begin_pairing,
    deck::cancel_pairing,
    deck::revoke_device,
    explore::get_explore_feed,
    explore::get_valorant_agents,
    explore::get_agent_voice_lines,
    explore::preview_voice_line,
    explore::import_voice_lines,
    explore::cancel_voice_line_import,
    explore::freesound_search,
    explore::import_freesound,
    explore::inspect_url,
    explore::import_url,
    explore::get_tool_status,
    explore::install_ytdlp,
    explore::transcribe_clip,
    updates::check_for_update,
    updates::install_update,
}

/// Clamp a JS number to an integer range (`NaN` → `min`).
pub(crate) fn clamp_number(value: f64, min: u32, max: u32) -> u32 {
    if value.is_nan() {
        return min;
    }
    value.round().clamp(f64::from(min), f64::from(max)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::tests::{api_ts, interface_keys};

    #[test]
    fn commands_match_api_ts_exactly() {
        let mut expected = interface_keys(&api_ts(), "Commands");
        expected.sort();
        let mut ours: Vec<String> = COMMAND_NAMES.iter().map(|s| s.to_string()).collect();
        ours.sort();
        let before = ours.len();
        ours.dedup();
        assert_eq!(before, ours.len(), "duplicate command names");
        assert_eq!(ours, expected);
    }

    #[test]
    fn numbers_are_clamped() {
        assert_eq!(clamp_number(f64::NAN, 1, 10), 1);
        assert_eq!(clamp_number(-3.0, 1, 10), 1);
        assert_eq!(clamp_number(4.6, 1, 10), 5);
        assert_eq!(clamp_number(1e12, 1, 10), 10);
    }
}
