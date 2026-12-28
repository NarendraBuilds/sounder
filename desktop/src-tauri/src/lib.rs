//! Sounder desktop app glue.
//!
//! STUB. The IPC contract (command names, argument names, return types, events) is defined by
//! `desktop/src/lib/api.ts`; every function there maps to a `#[tauri::command]` here with the
//! snake_case name and camelCase→snake_case arguments (Tauri's default conversion).

use sounder_model::AppState;

#[tauri::command]
fn get_app_state() -> Result<AppState, String> {
    Err("not implemented".into())
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|_app, _args, _cwd| {}))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![get_app_state])
        .run(tauri::generate_context!())
        .expect("error while running Sounder");
}
