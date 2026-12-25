//! The seventeen things the interface can ask for. Each forwards to `ops`.

use std::sync::Arc;

use memoger_core::duplicates::Progress;
use memoger_core::query::{Page, Query};
use memoger_core::rules::Place;
use memoger_core::volume::Drive;
use tauri::State;
use tauri::ipc::Channel;

use crate::dto::{
    AppError, DuplicatesFound, EmptyResult, GoalPlan, HeldList, HeldRef, ItemDetail, ItemRef, RemovalResult, RemovalReview, RestoreResult, ScanProgress,
    ScanRoot, Summary,
};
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

#[tauri::command(async)]
pub fn review_removal(state: App<'_>, scan: u32, nodes: Vec<u32>) -> Result<RemovalReview, AppError> {
    ops::review_removal(&state, scan, nodes)
}

#[tauri::command]
pub async fn remove_items(
    state: App<'_>,
    scan: u32,
    nodes: Vec<u32>,
    on_done: Channel<RemovalResult>,
) -> Result<Vec<RemovalResult>, AppError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        ops::remove_items(&state, scan, nodes, &mut |result| {
            let _ = on_done.send(result);
        })
    })
    .await
    .map_err(|error| AppError::Io { message: error.to_string() })?
}

#[tauri::command(async)]
pub fn list_held(state: App<'_>) -> HeldList {
    ops::list_held(&state)
}

#[tauri::command(async)]
pub fn restore_items(state: App<'_>, items: Vec<HeldRef>) -> Result<Vec<RestoreResult>, AppError> {
    ops::restore_items(&state, items)
}

#[tauri::command(async)]
pub fn empty_holding(state: App<'_>, items: Vec<HeldRef>) -> Result<Vec<EmptyResult>, AppError> {
    ops::empty_holding(&state, items)
}

#[tauri::command(async)]
pub fn open_place(place: Place) -> Result<(), AppError> {
    tauri_plugin_opener::open_url(ops::place_target(place), None::<&str>).map_err(|error| AppError::Io { message: error.to_string() })
}

#[tauri::command]
pub async fn find_duplicates(
    state: App<'_>,
    scan: u32,
    min_size: u64,
    on_progress: Channel<Progress>,
) -> Result<DuplicatesFound, AppError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        ops::find_duplicates(&state, scan, min_size, &|progress| {
            let _ = on_progress.send(progress);
        })
    })
    .await
    .map_err(|error| AppError::Io { message: error.to_string() })?
}

#[tauri::command(async)]
pub fn forget_duplicates(state: App<'_>, scan: u32) -> Result<(), AppError> {
    ops::forget_duplicates(&state, scan)
}

#[tauri::command(async)]
pub fn plan_goal(state: App<'_>, scan: u32, nodes: Vec<u32>, bytes: u64) -> Result<GoalPlan, AppError> {
    ops::plan_goal(&state, scan, nodes, bytes)
}

/// Asks Windows to start the app again as administrator, and closes this window if the owner
/// agreed. `false` when they declined.
#[tauri::command]
pub async fn look_as_administrator(app: tauri::AppHandle, state: App<'_>) -> Result<bool, AppError> {
    let state = state.inner().clone();
    let agreed = tauri::async_runtime::spawn_blocking(move || {
        ops::look_as_administrator(&state, memoger_core::winfs::start_as_administrator)
    })
    .await
    .map_err(|error| AppError::Io { message: error.to_string() })??;
    if agreed {
        app.exit(0);
    }
    Ok(agreed)
}
