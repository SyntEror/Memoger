//! The one scan the app holds, and whether another is running.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use memoger_core::index::Index;
use memoger_core::query::QueryEngine;
use memoger_core::volume::{last_access_recorded, usage};

pub(crate) struct Loaded {
    pub id: u32,
    pub index: Index,
    pub root: PathBuf,
    pub whole_drive: bool,
    pub engine: QueryEngine,
    pub drive_total: u64,
    pub drive_free: u64,
    pub last_access_recorded: bool,
}

pub struct AppState {
    pub(crate) loaded: Mutex<Option<Loaded>>,
    pub(crate) scanning: AtomicBool,
    pub(crate) cancel: AtomicBool,
    next_id: AtomicU32,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

impl AppState {
    pub fn new() -> Self {
        AppState {
            loaded: Mutex::new(None),
            scanning: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            next_id: AtomicU32::new(1),
        }
    }

    /// Makes `index` the current scan and returns its id. Ids of the scan it replaces stop working.
    pub fn load(&self, index: Index, root: PathBuf, whole_drive: bool) -> u32 {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        // A root that is gone by now only loses the drive figures, not the scan.
        let (drive_total, drive_free) = usage(&root).unwrap_or((0, 0));
        let loaded = Loaded {
            id,
            index,
            root,
            whole_drive,
            engine: QueryEngine::new(),
            drive_total,
            drive_free,
            last_access_recorded: last_access_recorded(),
        };
        // Dropping the old scan frees a lot of memory; do it after the lock is released.
        let previous = self.lock().replace(loaded);
        drop(previous);
        id
    }

    /// A panic while the lock was held leaves the scan itself intact, so carry on with it.
    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, Option<Loaded>> {
        self.loaded.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
