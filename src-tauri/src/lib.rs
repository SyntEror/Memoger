pub mod commands;
pub mod dto;
pub mod ops;
pub mod state;

use std::sync::Arc;

use tauri::Manager;

pub fn run() {
    let mut context = tauri::generate_context!();
    let elevated = memoger_core::winfs::is_elevated();
    if elevated {
        // Made below instead, with a data folder of its own.
        context.config_mut().app.windows[0].create = false;
    }
    tauri::Builder::default()
        // Registered for Rust-side use only ("Open in File Explorer"). The webview gets no permission for it.
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            // Without a data folder nothing is saved; the app works all the same.
            let scans = app.path().app_local_data_dir().ok().map(|data| data.join("scans"));
            app.manage(Arc::new(state::AppState::saving_in(scans)));
            if elevated {
                // The window that asked for this one may still be closing, and Windows does not let
                // a web view share its data folder with one that has other rights.
                let window = app.config().app.windows[0].clone();
                let data = app.path().app_local_data_dir()?.join("administrator");
                tauri::WebviewWindowBuilder::from_config(app.handle(), &window)?.data_directory(data).build()?;
            }
            Ok(())
        })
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
            commands::find_duplicates,
            commands::forget_duplicates,
            commands::plan_goal,
            commands::look_as_administrator,
        ])
        .run(context)
        .expect("error while running Memoger");
}
