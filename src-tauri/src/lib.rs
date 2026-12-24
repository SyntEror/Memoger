pub mod commands;
pub mod dto;
pub mod ops;
pub mod state;

use std::sync::Arc;

pub fn run() {
    tauri::Builder::default()
        // Registered for Rust-side use only ("Open in File Explorer"). The webview gets no permission for it.
        .plugin(tauri_plugin_opener::init())
        .manage(Arc::new(state::AppState::new()))
        .invoke_handler(tauri::generate_handler![
            commands::list_drives,
            commands::start_scan,
            commands::cancel_scan,
            commands::get_summary,
            commands::query_rows,
            commands::get_item,
            commands::open_in_explorer,
            commands::review_removal,
            commands::remove_items,
            commands::list_held,
            commands::restore_items,
            commands::empty_holding,
            commands::open_place,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Memoger");
}
