//! The one scan the app holds, and whether another is running.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use memoger_core::detect;
use memoger_core::holding::Holding;
use memoger_core::index::{Index, NodeId};
use memoger_core::query::QueryEngine;
use memoger_core::snapshot::Taken;
use memoger_core::volume::{fixed_ntfs_drives, last_access_recorded, usage};
use memoger_core::winfs::is_elevated;
use memoger_core::zone::{Classifier, Env};

use crate::dto::HeldRef;

/// The saved scans the current one can be compared with. Empty for a scan of one folder.
#[derive(Default)]
pub(crate) struct History {
    pub taken: Option<Taken>,
    /// When each was taken, newest first.
    pub earlier: Vec<i64>,
    /// Why the current scan could not be saved for later.
    pub not_saved: Option<String>,
}

pub(crate) struct Loaded {
    pub id: u32,
    pub index: Index,
    pub root: PathBuf,
    pub whole_drive: bool,
    pub engine: QueryEngine,
    pub drive_total: u64,
    pub drive_free: u64,
    pub last_access_recorded: bool,
    /// Something was moved, put back or deleted for good since this scan.
    pub stale: bool,
    /// The items moved during this scan, by where they are held.
    pub moved: HashMap<HeldRef, NodeId>,
    pub history: History,
}

pub struct AppState {
    pub(crate) loaded: Mutex<Option<Loaded>>,
    pub(crate) scanning: AtomicBool,
    pub(crate) cancel: AtomicBool,
    /// Held by whatever reads or changes a holding area: reading one settles what an
    /// interrupted run left, and a move that is still going on looks like one. Taken before
    /// `loaded`, never while holding it.
    pub(crate) holding: Mutex<()>,
    /// The app runs as administrator, so removal is off.
    pub(crate) elevated: bool,
    /// Where scans are saved: a folder in the app's own data folder. `None` saves nothing.
    pub(crate) scans: Option<PathBuf>,
    /// Tests: the one holding area, as drive 'T'.
    test_holding: Option<PathBuf>,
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
            holding: Mutex::new(()),
            elevated: is_elevated(),
            scans: None,
            test_holding: None,
            next_id: AtomicU32::new(1),
        }
    }

    /// Keeps whole-drive scans in `scans`, for "What grew".
    pub fn saving_in(scans: Option<PathBuf>) -> Self {
        AppState { scans, ..Self::new() }
    }

    /// Every holding area lives in this folder instead of at a drive's root (its refs carry
    /// the drive letter 'T'), and no location is known.
    #[cfg(test)]
    pub fn for_tests(holding: PathBuf) -> Self {
        AppState { elevated: false, test_holding: Some(holding), ..Self::new() }
    }

    /// The known locations on this PC, looked up now, and the stores packages are linked from.
    pub(crate) fn locations(&self) -> (Classifier, Vec<PathBuf>) {
        if self.test_holding.is_some() {
            return (Classifier::new(Vec::new()), Vec::new());
        }
        let env = Env::from_process();
        (detect::classifier(&env), detect::shared_stores(&env))
    }

    /// The drives that can have a holding area.
    pub(crate) fn holding_drives(&self) -> Vec<char> {
        match self.test_holding {
            Some(_) => vec!['T'],
            None => fixed_ntfs_drives().into_iter().map(|drive| drive.letter).collect(),
        }
    }

    /// The holding area of a drive. `None` for a letter that is not one of `holding_drives`.
    pub(crate) fn holding_on(&self, drive: char) -> Option<Holding> {
        let known = self.holding_drives().contains(&drive);
        known.then(|| self.test_holding.clone().map_or_else(|| Holding::for_drive(drive), Holding::at))
    }

    /// The drive whose holding area takes what is at `path`.
    pub(crate) fn drive_of(&self, path: &Path) -> Option<char> {
        if self.test_holding.is_some() {
            return Some('T');
        }
        match path.components().next()? {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => Some((letter as char).to_ascii_uppercase()),
                _ => None,
            },
            _ => None,
        }
    }

    pub(crate) fn lock_holding(&self) -> std::sync::MutexGuard<'_, ()> {
        self.holding.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Makes `index` the current scan and returns its id. Ids of the scan it replaces stop working.
    pub fn load(&self, index: Index, root: PathBuf, whole_drive: bool) -> u32 {
        self.load_with(index, root, whole_drive, History::default())
    }

    pub(crate) fn load_with(&self, index: Index, root: PathBuf, whole_drive: bool, history: History) -> u32 {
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
            stale: false,
            moved: HashMap::new(),
            history,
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
