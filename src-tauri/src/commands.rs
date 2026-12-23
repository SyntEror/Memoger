//! The seven things the interface can ask for. Each forwards to `ops`.

use std::sync::Arc;

use memoger_core::query::{Page, Query};
use memoger_core::volume::Drive;
use tauri::State;
use tauri::ipc::Channel;

use crate::dto::{AppError, ItemDetail, ItemRef, ScanProgress, ScanRoot, Summary};
use crate::ops;
use crate::state::AppState;

type App<'a> = State<'a, Arc<AppState>>;

#[tauri::command(async)]
pub fn list_drives() -> Vec<Drive> {
    ops::list_drives()
}

#[tauri::command]
pub async fn start_scan(state: App<'_>, root: ScanRoot, on_progress: Channel<ScanProgress>) -> Result<u32, AppError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        ops::start_scan(&state, root, &mut |progress| {
            // A window that has gone away just stops listening.
            let _ = on_progress.send(progress);
        })
    })
    .await
    .map_err(|error| AppError::Io { message: error.to_string() })?
}

#[tauri::command]
pub fn cancel_scan(state: App<'_>) {
    ops::cancel_scan(&state);
}

#[tauri::command(async)]
pub fn get_summary(state: App<'_>) -> Result<Summary, AppError> {
    ops::get_summary(&state)
}

#[tauri::command(async)]
pub fn query_rows(state: App<'_>, scan: u32, query: Query) -> Result<Page, AppError> {
    ops::query_rows(&state, scan, query)
}

#[tauri::command(async)]
pub fn get_item(state: App<'_>, item: ItemRef) -> Result<ItemDetail, AppError> {
    ops::get_item(&state, item)
}

#[tauri::command(async)]
pub fn open_in_explorer(state: App<'_>, item: ItemRef) -> Result<(), AppError> {
    let path = ops::resolve_path(&state, item)?;
    tauri_plugin_opener::reveal_item_in_dir(path).map_err(|error| AppError::Io { message: error.to_string() })
}
