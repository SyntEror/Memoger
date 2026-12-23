//! What each command does. Everything from the interface is checked here: ids against the
//! current scan, a drive letter against the drives Windows lists. `commands.rs` only forwards.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use memoger_core::detect::{detect_zones, shared_stores};
use memoger_core::index::{NodeId, NodeKind};
use memoger_core::query::{Page, Query};
use memoger_core::scan::{ScanError, ScanOptions, scan};
use memoger_core::volume::{Drive, fixed_ntfs_drives, reconcile};
use memoger_core::zone::{Classifier, Env};

use crate::dto::{AppError, ItemDetail, ItemRef, ScanProgress, ScanRoot, Summary};
use crate::state::{AppState, Loaded};

pub fn list_drives() -> Vec<Drive> {
    fixed_ntfs_drives()
}

/// The current scan, if `scan` is its id.
fn current(loaded: &mut Option<Loaded>, scan: u32) -> Result<&mut Loaded, AppError> {
    match loaded {
        None => Err(AppError::NoScan),
        Some(l) if l.id != scan => Err(AppError::StaleScan),
        Some(l) => Ok(l),
    }
}

/// Clears the "a scan is running" mark however the scan ends.
struct Running<'a>(&'a AtomicBool);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Scans and replaces the current scan; returns the new scan's id. A scan that cannot start
/// leaves the current one as it was; one that is cancelled leaves nothing loaded.
pub fn start_scan(
    state: &AppState,
    root: ScanRoot,
    on_progress: &mut dyn FnMut(ScanProgress),
) -> Result<u32, AppError> {
    if state.scanning.swap(true, Ordering::SeqCst) {
        return Err(AppError::ScanRunning);
    }
    let _running = Running(&state.scanning);
    state.cancel.store(false, Ordering::SeqCst);

    let (path, whole_drive, above) = match root {
        ScanRoot::Drive { letter } => {
            let letter = letter.to_ascii_uppercase();
            if !fixed_ntfs_drives().iter().any(|drive| drive.letter == letter) {
                return Err(AppError::NotFound);
            }
            (PathBuf::from(format!("{letter}:\\")), true, None)
        }
        ScanRoot::Folder { item } => {
            let mut guard = state.lock();
            let loaded = current(&mut guard, item.scan)?;
            let info = loaded.index.info(NodeId(item.node)).ok_or(AppError::NotFound)?;
            if info.kind != NodeKind::Dir {
                return Err(AppError::NotAFolder);
            }
            // The folders above (and any project file in them) are out of the new scan's sight.
            (loaded.index.path(info.id).ok_or(AppError::NotFound)?, false, loaded.index.inherited(info.id))
        }
    };

    // Two scans of a full drive do not fit in memory together (2.5 GB measured), so the current
    // one is let go before the drive is read again. First make sure the new one can start.
    std::fs::read_dir(&path).map_err(|error| AppError::Io { message: error.to_string() })?;
    *state.lock() = None;
    let env = Env::from_process();
    let index = scan(
        &path,
        Classifier::new(detect_zones(&env)),
        &shared_stores(&env),
        &ScanOptions { above, ..ScanOptions::default() },
        &state.cancel,
        &mut |totals, current| {
            on_progress(ScanProgress { totals: totals.clone(), current: current.to_string_lossy().into_owned() })
        },
    )
    .map_err(|error| match error {
        ScanError::Cancelled => AppError::Cancelled,
        ScanError::RootUnreadable(error) => AppError::Io { message: error.to_string() },
    })?;
    Ok(state.load(index, path, whole_drive))
}

pub fn cancel_scan(state: &AppState) {
    state.cancel.store(true, Ordering::SeqCst);
}

pub fn get_summary(state: &AppState) -> Result<Summary, AppError> {
    let guard = state.lock();
    let loaded = guard.as_ref().ok_or(AppError::NoScan)?;
    let totals = loaded.index.totals();
    let unreadable = loaded.index.unreadable();
    let reconciliation = loaded
        .whole_drive
        .then(|| reconcile(loaded.drive_total.saturating_sub(loaded.drive_free), totals.disk_bytes, unreadable.clone()));
    Ok(Summary {
        scan: loaded.id,
        root: loaded.root.to_string_lossy().into_owned(),
        root_node: loaded.index.root().0,
        whole_drive: loaded.whole_drive,
        totals,
        reconciliation,
        unreadable: unreadable.iter().map(|path| path.to_string_lossy().into_owned()).collect(),
        drive_total: loaded.drive_total,
        drive_free: loaded.drive_free,
        last_access_recorded: loaded.last_access_recorded,
    })
}

pub fn query_rows(state: &AppState, scan: u32, query: Query) -> Result<Page, AppError> {
    let mut guard = state.lock();
    let loaded = current(&mut guard, scan)?;
    let now_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    Ok(loaded.engine.run(&loaded.index, &query, now_ms))
}

pub fn get_item(state: &AppState, item: ItemRef) -> Result<ItemDetail, AppError> {
    let mut guard = state.lock();
    let loaded = current(&mut guard, item.scan)?;
    let info = loaded.index.info(NodeId(item.node)).ok_or(AppError::NotFound)?;
    let path = loaded.index.path(info.id).ok_or(AppError::NotFound)?;
    Ok(ItemDetail {
        category_bytes: loaded.index.category_bytes(info.id),
        path: path.to_string_lossy().into_owned(),
        info,
    })
}

/// The exact path of an item, as the scan read it. The only way a path leaves a scan.
pub fn resolve_path(state: &AppState, item: ItemRef) -> Result<PathBuf, AppError> {
    let mut guard = state.lock();
    let loaded = current(&mut guard, item.scan)?;
    loaded.index.path(NodeId(item.node)).ok_or(AppError::NotFound)
}

#[cfg(test)]
mod tests {
    use super::*;
    use memoger_core::fixtures::{find, sample_index};
    use memoger_core::query::{Filter, Scope, Sort};
    use memoger_core::scan::{ScanOptions, scan};
    use memoger_core::zone::Classifier;
    use std::sync::atomic::{AtomicBool, Ordering};

    const NOW: i64 = 1_797_984_000_000;

    /// A state holding the sample drive as its first scan.
    fn loaded() -> (AppState, u32) {
        let state = AppState::new();
        let scan = state.load(sample_index(NOW), r"C:\".into(), true);
        (state, scan)
    }

    fn files_query() -> Query {
        Query { scope: Scope::Files, filter: Filter::default(), sort: Sort::Size, descending: true, offset: 0, limit: 50 }
    }

    /// The ref of the item at `path` in the sample drive.
    fn item(scan: u32, path: &str) -> ItemRef {
        ItemRef { scan, node: find(&sample_index(NOW), path).0 }
    }

    fn quiet() -> impl FnMut(ScanProgress) {
        |_| {}
    }

    #[test]
    fn stale_scan_id_is_rejected() {
        let (s, _) = loaded();
        assert!(matches!(query_rows(&s, 99, files_query()), Err(AppError::StaleScan)));
        assert!(matches!(get_item(&s, ItemRef { scan: 99, node: 0 }), Err(AppError::StaleScan)));
        assert!(matches!(resolve_path(&s, ItemRef { scan: 99, node: 0 }), Err(AppError::StaleScan)));
    }

    #[test]
    fn ids_from_before_a_rescan_stop_working() {
        let (s, first) = loaded();
        assert!(query_rows(&s, first, files_query()).is_ok());
        let second = s.load(sample_index(NOW), r"C:\".into(), true);
        assert_ne!(first, second);
        assert!(matches!(query_rows(&s, first, files_query()), Err(AppError::StaleScan)));
        assert_eq!(query_rows(&s, second, files_query()).unwrap().total, 5);
    }

    #[test]
    fn unknown_node_is_not_found() {
        let (s, scan) = loaded();
        assert!(matches!(get_item(&s, ItemRef { scan, node: 9_999_999 }), Err(AppError::NotFound)));
        assert!(matches!(resolve_path(&s, ItemRef { scan, node: 9_999_999 }), Err(AppError::NotFound)));
    }

    #[test]
    fn no_scan_yet() {
        let s = AppState::new();
        assert!(matches!(get_summary(&s), Err(AppError::NoScan)));
        assert!(matches!(query_rows(&s, 1, files_query()), Err(AppError::NoScan)));
    }

    #[test]
    fn second_scan_while_running_is_rejected() {
        let (s, _) = loaded();
        s.scanning.store(true, Ordering::SeqCst);
        let letter = list_drives()[0].letter;
        assert!(matches!(start_scan(&s, ScanRoot::Drive { letter }, &mut quiet()), Err(AppError::ScanRunning)));
    }

    #[test]
    fn unknown_drive_letter_is_rejected() {
        let (s, _) = loaded();
        assert!(matches!(start_scan(&s, ScanRoot::Drive { letter: '#' }, &mut quiet()), Err(AppError::NotFound)));
        assert!(!s.scanning.load(Ordering::SeqCst));
    }

    #[test]
    fn folder_root_must_be_a_folder_of_this_scan() {
        let (s, scan) = loaded();
        let a_file = item(scan, r"C:\media\holiday.mp4");
        assert!(matches!(start_scan(&s, ScanRoot::Folder { item: a_file }, &mut quiet()), Err(AppError::NotAFolder)));
        let stale = ItemRef { scan: 99, node: 0 };
        assert!(matches!(start_scan(&s, ScanRoot::Folder { item: stale }, &mut quiet()), Err(AppError::StaleScan)));
    }

    #[test]
    fn summary_has_reconciliation_only_for_a_whole_drive() {
        let (s, scan) = loaded();
        let summary = get_summary(&s).unwrap();
        assert_eq!((summary.scan, summary.root.as_str(), summary.whole_drive), (scan, r"C:\", true));
        assert_eq!(summary.root_node, sample_index(NOW).root().0, "the interface starts its list at this item");
        assert_eq!(summary.totals.disk_bytes, 951);
        let r = summary.reconciliation.expect("a whole-drive scan is reconciled");
        assert_eq!(r.scanned, 951);
        assert_eq!(r.used, r.scanned + r.unaccounted);
        assert_eq!(r.used, summary.drive_total - summary.drive_free);

        s.load(sample_index(NOW), r"C:\".into(), false);
        assert!(get_summary(&s).unwrap().reconciliation.is_none());
    }

    #[test]
    fn resolve_path_returns_the_exact_path() {
        let (s, scan) = loaded();
        let path = resolve_path(&s, item(scan, r"C:\media\holiday.mp4")).unwrap();
        assert_eq!(path, std::path::Path::new(r"C:\media\holiday.mp4"));
    }

    #[test]
    fn item_detail_has_the_path_and_the_bytes_per_category() {
        let (s, scan) = loaded();
        let detail = get_item(&s, item(scan, r"C:\media")).unwrap();
        assert_eq!(detail.path, r"C:\media");
        assert_eq!(detail.info.disk_size, 850);
        assert_eq!(detail.category_bytes[memoger_core::category::Category::Videos.index()], 800);
    }

    /// A state whose loaded scan is a real temporary folder: `root\sub\a.bin`, `root\sub\deep\b.bin`.
    fn real_scan() -> (tempfile::TempDir, AppState, u32) {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join(r"sub\deep")).unwrap();
        std::fs::write(t.path().join(r"sub\a.bin"), vec![1u8; 70_000]).unwrap();
        std::fs::write(t.path().join(r"sub\deep\b.bin"), vec![1u8; 70_000]).unwrap();
        let index = scan(t.path(), Classifier::new(vec![]), &[], &ScanOptions::default(), &AtomicBool::new(false), &mut |_, _| {})
            .unwrap();
        let state = AppState::new();
        let id = state.load(index, t.path().to_path_buf(), false);
        (t, state, id)
    }

    /// The ref of the root's child called `name`.
    fn child(state: &AppState, scan: u32, name: &str) -> ItemRef {
        let mut query = files_query();
        query.scope = Scope::Children { parent: memoger_core::index::NodeId(0) };
        let page = query_rows(state, scan, query).unwrap();
        let node = page
            .rows
            .iter()
            .find_map(|row| match row {
                memoger_core::query::Row::Item(info) if info.name == name => Some(info.id.0),
                _ => None,
            })
            .unwrap();
        ItemRef { scan, node }
    }

    #[test]
    fn scanning_a_folder_of_the_current_scan_replaces_it() {
        let (t, s, first) = real_scan();
        let sub = child(&s, first, "sub");
        let mut reports = 0;
        let second = start_scan(&s, ScanRoot::Folder { item: sub }, &mut |_| reports += 1).unwrap();
        assert_ne!(first, second);
        assert!(reports >= 1);
        let summary = get_summary(&s).unwrap();
        assert_eq!(summary.root, t.path().join("sub").to_string_lossy());
        assert!(!summary.whole_drive && summary.reconciliation.is_none());
        assert_eq!(summary.totals.files, 2);
        assert!(!s.scanning.load(Ordering::SeqCst), "the scanning mark is cleared when a scan ends");
    }

    #[test]
    fn a_new_scan_frees_the_previous_one_before_it_reads_the_drive() {
        // Two scans of a full drive do not fit in memory together.
        let (_t, s, first) = real_scan();
        let sub = child(&s, first, "sub");
        let mut loaded_while_scanning = Vec::new();
        start_scan(&s, ScanRoot::Folder { item: sub }, &mut |_| loaded_while_scanning.push(get_summary(&s).is_ok()))
            .unwrap();
        assert!(!loaded_while_scanning.is_empty());
        assert!(loaded_while_scanning.iter().all(|loaded| !loaded), "the earlier scan was still held");
    }

    #[test]
    fn a_cancelled_scan_leaves_nothing_loaded() {
        let (_t, s, first) = real_scan();
        let sub = child(&s, first, "sub");
        // The first progress report comes while the folder below is still waiting to be read.
        let result = start_scan(&s, ScanRoot::Folder { item: sub }, &mut |_| cancel_scan(&s));
        assert!(matches!(result, Err(AppError::Cancelled)));
        assert!(matches!(get_summary(&s), Err(AppError::NoScan)));
        assert!(!s.scanning.load(Ordering::SeqCst));
    }

    #[test]
    fn a_folder_that_cannot_be_read_keeps_the_current_scan() {
        let (t, s, first) = real_scan();
        let sub = child(&s, first, "sub");
        std::fs::remove_dir_all(t.path().join("sub")).unwrap();
        let result = start_scan(&s, ScanRoot::Folder { item: sub }, &mut quiet());
        assert!(matches!(result, Err(AppError::Io { .. })));
        assert_eq!(get_summary(&s).unwrap().scan, first);
    }

    #[test]
    fn a_folder_scanned_alone_keeps_the_project_it_belongs_to() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join(r"src\deep")).unwrap();
        std::fs::create_dir(t.path().join(".git")).unwrap();
        std::fs::write(t.path().join(r"src\deep\main.rs"), b"fn main() {}").unwrap();
        let index = scan(t.path(), Classifier::new(vec![]), &[], &ScanOptions::default(), &AtomicBool::new(false), &mut |_, _| {})
            .unwrap();
        let s = AppState::new();
        let first = s.load(index, t.path().to_path_buf(), false);
        // The .git that makes this a project is above `src`, out of sight of a scan of `src`.
        let second = start_scan(&s, ScanRoot::Folder { item: child(&s, first, "src") }, &mut quiet()).unwrap();
        let page = query_rows(&s, second, files_query()).unwrap();
        let memoger_core::query::Row::Item(file) = &page.rows[0] else { panic!("expected a file") };
        let owner = file.owner.clone().expect("the file lost its owner");
        assert_eq!(owner.name, t.path().file_name().unwrap().to_string_lossy());
        assert_eq!(owner.kind, memoger_core::zone::OwnerKind::Project);
    }

    #[test]
    fn a_folder_scan_also_lists_the_folders_that_refused_access() {
        use memoger_core::fixtures::{Tree, dir};
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("locked", 1)]);
        let locked = t.dir_id(r"C:\locked");
        t.builder.mark_unreadable(locked);
        let s = AppState::new();
        s.load(t.finish(&[]), r"C:\".into(), false);
        let summary = get_summary(&s).unwrap();
        assert!(summary.reconciliation.is_none());
        assert_eq!(summary.unreadable, vec![r"C:\locked".to_string()]);
    }

    #[test]
    fn errors_reach_the_interface_tagged_by_kind() {
        assert_eq!(serde_json::to_value(AppError::StaleScan).unwrap(), serde_json::json!({ "kind": "staleScan" }));
        assert_eq!(
            serde_json::to_value(AppError::Io { message: "x".into() }).unwrap(),
            serde_json::json!({ "kind": "io", "message": "x" })
        );
        let root: ScanRoot = serde_json::from_str(r#"{"kind":"drive","letter":"C"}"#).unwrap();
        assert!(matches!(root, ScanRoot::Drive { letter: 'C' }));
        let root: ScanRoot = serde_json::from_str(r#"{"kind":"folder","item":{"scan":3,"node":7}}"#).unwrap();
        assert!(matches!(root, ScanRoot::Folder { item: ItemRef { scan: 3, node: 7 } }));
    }
}
