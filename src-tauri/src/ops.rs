//! What each command does. Everything from the interface is checked here: ids against the
//! current scan, a drive letter against the drives Windows lists. `commands.rs` only forwards.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use memoger_core::duplicates;
use memoger_core::explain::explain;
use memoger_core::frees::frees_on_disk;
use memoger_core::goal;
use memoger_core::holding::{HoldError, Holding};
use memoger_core::index::{Index, NodeId, NodeKind};
use memoger_core::query::{Page, Query, Scope};
use memoger_core::remove::{Outcome, remove};
use memoger_core::rules::{Place, Verdict};
use memoger_core::scan::{ScanError, ScanOptions, scan};
use memoger_core::snapshot::{self, Snapshot, Taken};
use memoger_core::volume::{Drive, fixed_ntfs_drives, reconcile};

use crate::dto::{
    AppError, DuplicatesFound, EmptyResult, GoalPlan, HeldEntry, HeldList, HeldRef, ItemDetail, ItemRef, PlannedItem, RemovalLine,
    RemovalResult, RemovalReview, RestoreResult, ScanProgress, ScanRoot, SharedPackages, Summary,
};
use crate::state::{AppState, History, Loaded};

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

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as i64)
}

/// Clears the "a scan is running" mark however the scan, or the removal, ends.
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

    let (path, drive, above) = match root {
        ScanRoot::Drive { letter } => {
            let letter = letter.to_ascii_uppercase();
            let drive = fixed_ntfs_drives().into_iter().find(|drive| drive.letter == letter).ok_or(AppError::NotFound)?;
            (PathBuf::from(format!("{letter}:\\")), Some(drive), None)
        }
        ScanRoot::Folder { item } => {
            let mut guard = state.lock();
            let loaded = current(&mut guard, item.scan)?;
            let info = loaded.index.info(NodeId(item.node)).ok_or(AppError::NotFound)?;
            if info.kind != NodeKind::Dir {
                return Err(AppError::NotAFolder);
            }
            // The folders above (and any project file in them) are out of the new scan's sight.
            (loaded.index.path(info.id).ok_or(AppError::NotFound)?, None, loaded.index.inherited(info.id))
        }
    };

    // Two scans of a full drive do not fit in memory together (2.5 GB measured), so the current
    // one is let go before the drive is read again. First make sure the new one can start.
    std::fs::read_dir(&path).map_err(|error| AppError::Io { message: error.to_string() })?;
    *state.lock() = None;
    let (classifier, shared_stores) = state.locations();
    let index = scan(
        &path,
        classifier,
        &shared_stores,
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
    let history = drive.as_ref().map(|drive| remember(state, &index, drive, now_ms())).unwrap_or_default();
    Ok(state.load_with(index, path, drive.is_some(), history))
}

/// Saves a scan of a whole drive, and looks up which earlier ones it can be compared with. A
/// scan that cannot be saved is still a scan: that is told, and nothing else fails.
fn remember(state: &AppState, index: &Index, drive: &Drive, at_ms: i64) -> History {
    let Some(dir) = &state.scans else { return History::default() };
    let taken = Taken { at_ms, letter: drive.letter, label: drive.label.clone(), total: drive.total, elevated: state.elevated };
    let not_saved = snapshot::save(dir, &Snapshot::of(index, taken.clone())).err().map(|error| error.to_string());
    History { earlier: snapshot::earlier(dir, &taken), taken: Some(taken), not_saved }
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
        stale: loaded.stale,
        elevated: state.elevated,
        earlier: loaded.history.earlier.clone(),
        not_saved: loaded.history.not_saved.clone(),
    })
}

pub fn query_rows(state: &AppState, scan: u32, query: Query) -> Result<Page, AppError> {
    let mut guard = state.lock();
    let loaded = current(&mut guard, scan)?;
    if let Scope::Grew { since } = query.scope {
        if !loaded.engine.compares_with(since) {
            // Only a scan the summary offered; the file may be gone since.
            let offered = loaded.history.taken.as_ref().filter(|_| loaded.history.earlier.contains(&since));
            let earlier = offered.zip(state.scans.as_ref()).and_then(|(now, dir)| snapshot::load(dir, now, since));
            loaded.engine.compare_with(earlier.ok_or(AppError::NotFound)?);
        }
    }
    Ok(loaded.engine.run(&loaded.index, &query, now_ms()))
}

pub fn get_item(state: &AppState, item: ItemRef) -> Result<ItemDetail, AppError> {
    let mut guard = state.lock();
    let loaded = current(&mut guard, item.scan)?;
    let RemovalLine { info, path, explanation } = line(&loaded.index, NodeId(item.node))?;
    Ok(ItemDetail { category_bytes: loaded.index.category_bytes(info.id), path, info, explanation })
}

fn line(index: &Index, id: NodeId) -> Result<RemovalLine, AppError> {
    let (Some(info), Some(path), Some(explanation)) = (index.info(id), index.path(id), explain(index, id)) else {
        return Err(AppError::NotFound);
    };
    Ok(RemovalLine { info, path: path.to_string_lossy().into_owned(), explanation })
}

/// The removal list, sorted into what would move and what would not.
struct Sorted {
    safe: Vec<RemovalLine>,
    review: Vec<RemovalLine>,
    refused: Vec<RemovalLine>,
    /// The ids of `safe` and `review`.
    going: Vec<NodeId>,
}

fn sort_out(loaded: &Loaded, nodes: Vec<u32>) -> Result<Sorted, AppError> {
    let index = &loaded.index;
    // A folder's id is lower than that of anything inside it, so it comes first.
    let mut ids: Vec<NodeId> = nodes.into_iter().map(NodeId).collect();
    ids.sort_unstable();
    ids.dedup();
    let lines: Vec<(NodeId, RemovalLine)> = ids.into_iter().map(|id| Ok((id, line(index, id)?))).collect::<Result<_, AppError>>()?;
    let movable: Vec<NodeId> = lines.iter().filter(|(_, line)| line.explanation.cannot_remove.is_none()).map(|(id, _)| *id).collect();
    let blocked = loaded.engine.duplicates().map(|known| known.blocked(index, &movable)).unwrap_or_default();
    let mut sorted = Sorted { safe: Vec::new(), review: Vec::new(), refused: Vec::new(), going: Vec::new() };
    for (id, mut line) in lines {
        let mut above = line.info.parent;
        while let Some(at) = above.filter(|at| !sorted.going.contains(at)) {
            above = index.info(at).and_then(|info| info.parent);
        }
        if let Some(outer) = above.and_then(|at| index.info(at)) {
            line.explanation.cannot_remove = Some(format!("Already included with {}.", outer.name));
        } else if let Some(why) = blocked.get(&id) {
            line.explanation.cannot_remove = Some(why.clone());
        }
        if line.explanation.cannot_remove.is_some() {
            sorted.refused.push(line);
            continue;
        }
        sorted.going.push(id);
        if line.info.verdict == Verdict::Safe { sorted.safe.push(line) } else { sorted.review.push(line) }
    }
    Ok(sorted)
}

/// Sorts the removal list into what would move and what would not. Changes nothing.
pub fn review_removal(state: &AppState, scan: u32, nodes: Vec<u32>) -> Result<RemovalReview, AppError> {
    let mut guard = state.lock();
    let loaded = current(&mut guard, scan)?;
    let holding = state.drive_of(&loaded.root).and_then(|drive| state.holding_on(drive)).ok_or(AppError::NotFound)?;
    let Sorted { safe, review, refused, going } = sort_out(loaded, nodes)?;
    let frees = frees_on_disk(&loaded.index, &going);
    Ok(RemovalReview { safe, review, refused, frees, holding: holding.folder().to_string_lossy().into_owned() })
}

/// Which Safe items to add to the removal list so that it frees `bytes`. Changes nothing.
pub fn plan_goal(state: &AppState, scan: u32, nodes: Vec<u32>, bytes: u64) -> Result<GoalPlan, AppError> {
    let mut guard = state.lock();
    let loaded = current(&mut guard, scan)?;
    let going = sort_out(loaded, nodes)?.going;
    let index = &loaded.index;
    let plan = goal::plan(index, &going, bytes, now_ms());
    let item = |id: &NodeId| Some(PlannedItem { info: index.info(*id)?, path: index.path(*id)?.to_string_lossy().into_owned() });
    Ok(GoalPlan {
        add: plan.add.iter().filter_map(item).collect(),
        listed: plan.listed,
        total: plan.total,
        short: plan.short,
        shared: plan.shared.map(|shared| SharedPackages { nodes: shared.items.iter().map(|id| id.0).collect(), frees: shared.frees }),
        review: plan.review.iter().filter_map(item).collect(),
    })
}

/// Compares the contents of the Review files of at least `min_size` bytes. The scan is only
/// locked to pick the files and to keep the answer, so the lists stay usable meanwhile; another
/// scan or a removal has to wait. `cancel_scan` stops it.
pub fn find_duplicates(
    state: &AppState,
    scan: u32,
    min_size: u64,
    on_progress: &(dyn Fn(duplicates::Progress) + Sync),
) -> Result<DuplicatesFound, AppError> {
    if state.scanning.swap(true, Ordering::SeqCst) {
        return Err(AppError::ScanRunning);
    }
    let _running = Running(&state.scanning);
    state.cancel.store(false, Ordering::SeqCst);
    let files = duplicates::candidates(&current(&mut state.lock(), scan)?.index, min_size);
    let mut found = duplicates::find(files, &state.cancel, on_progress).ok_or(AppError::Cancelled)?;
    let answer = DuplicatesFound { sets: found.sets.len(), unread: found.unread, dates_may_move: found.dates_may_move };
    let mut guard = state.lock();
    let engine = &mut current(&mut guard, scan)?.engine;
    if let Some(before) = engine.duplicates() {
        found.keep_from(before.clone());
    }
    engine.set_duplicates(Some(found));
    Ok(answer)
}

/// Starts the app again as administrator with `start`, which asks Windows and says whether the
/// owner agreed. On `true` this window is to close. Nothing that reads or changes the drive runs
/// meanwhile, and after a yes nothing starts any more, so nothing is cut off by the closing.
pub fn look_as_administrator(state: &AppState, start: impl FnOnce() -> std::io::Result<bool>) -> Result<bool, AppError> {
    if state.elevated {
        return Err(AppError::Elevated);
    }
    if state.scanning.swap(true, Ordering::SeqCst) {
        return Err(AppError::ScanRunning);
    }
    let running = Running(&state.scanning);
    let holding = state.lock_holding();
    let agreed = start().map_err(|error| AppError::Io { message: error.to_string() })?;
    if agreed {
        // Held until the process ends.
        std::mem::forget((running, holding));
    }
    Ok(agreed)
}

/// Drops what the searches found, and with it the rule that the last copy stays.
pub fn forget_duplicates(state: &AppState, scan: u32) -> Result<(), AppError> {
    current(&mut state.lock(), scan)?.engine.set_duplicates(None);
    Ok(())
}

/// Moves the items into the holding area of their drive, each one read again first. The scan
/// is locked meanwhile, so the lists wait.
pub fn remove_items(
    state: &AppState,
    scan: u32,
    nodes: Vec<u32>,
    on_done: &mut dyn FnMut(RemovalResult),
) -> Result<Vec<RemovalResult>, AppError> {
    if state.elevated {
        return Err(AppError::Elevated);
    }
    if state.scanning.swap(true, Ordering::SeqCst) {
        return Err(AppError::ScanRunning);
    }
    let _running = Running(&state.scanning);
    let _holding = state.lock_holding();
    let mut guard = state.lock();
    let loaded = current(&mut guard, scan)?;
    let items: Vec<NodeId> = nodes.into_iter().map(NodeId).collect();
    if items.iter().any(|&id| loaded.index.info(id).is_none()) {
        return Err(AppError::NotFound);
    }
    // Everything in a scan is on the drive the scan is on.
    let drive = state.drive_of(&loaded.root).ok_or(AppError::NotFound)?;
    let folder = state.holding_on(drive).ok_or(AppError::NotFound)?.folder().to_path_buf();
    // Looked up afresh: a program installed since the scan is known now.
    let (classifier, _) = state.locations();
    let result = |id: NodeId, outcome: &Outcome| match outcome.clone() {
        Outcome::Moved { held } => RemovalResult::Moved { node: id.0, held: HeldRef { drive, id: held } },
        Outcome::Skipped { why } => RemovalResult::Skipped { node: id.0, why },
        Outcome::Refused { why } => RemovalResult::Refused { node: id.0, why },
    };
    let holding_for = |_: &std::path::Path| Holding::at(folder.clone());
    let known = loaded.engine.duplicates();
    let done = remove(&mut loaded.index, &items, &classifier, &holding_for, now_ms(), known, &mut |id, outcome| {
        on_done(result(id, outcome))
    });
    for (id, outcome) in &done {
        if let Outcome::Moved { held } = outcome {
            loaded.stale = true;
            loaded.moved.insert(HeldRef { drive, id: *held }, *id);
        }
    }
    Ok(done.iter().map(|(id, outcome)| result(*id, outcome)).collect())
}

/// Everything held, on every drive. Creates nothing, and as administrator settles nothing.
pub fn list_held(state: &AppState) -> HeldList {
    let _holding = state.lock_holding();
    let mut list = HeldList { elevated: state.elevated, ..HeldList::default() };
    for drive in state.holding_drives() {
        let Some(holding) = state.holding_on(drive) else { continue };
        let opened = if state.elevated { holding.look().map(|items| (items, Vec::new())) } else { holding.open(now_ms()) };
        match opened {
            Ok((items, settled)) => {
                list.items.extend(items.into_iter().map(|item| HeldEntry { at: HeldRef { drive, id: item.id }, item }));
                list.settled.extend(settled);
            }
            Err(why) => {
                list.unusable.push(format!("{}: {why}", holding.folder().display()));
                continue;
            }
        }
        match holding.strays() {
            Ok(strays) if strays.is_empty() => {}
            Ok(strays) => list.unusable.push(lost_track_of(&strays)),
            Err(why) => list.unusable.push(format!("{}: {why}", holding.folder().display())),
        }
    }
    list.size = list.items.iter().map(|held| held.item.size).sum();
    list.frees = list.items.iter().map(|held| held.item.frees).sum();
    list
}

/// What the owner reads when the journal no longer says where held things came from.
fn lost_track_of(strays: &[PathBuf]) -> String {
    const NAMED: usize = 5;
    let mut names: Vec<String> = strays.iter().take(NAMED).map(|path| path.display().to_string()).collect();
    if strays.len() > NAMED {
        names.push(format!("{} more", strays.len() - NAMED));
    }
    format!(
        "Memoger's record of where these came from is damaged or missing, so it cannot put them back or delete them. \
         They are still there; you can move them out in File Explorer: {}.",
        names.join(", ")
    )
}

/// Puts items back where they came from. Never overwrites.
pub fn restore_items(state: &AppState, items: Vec<HeldRef>) -> Result<Vec<RestoreResult>, AppError> {
    if state.elevated {
        return Err(AppError::Elevated);
    }
    let _holding = state.lock_holding();
    let restore = |at: HeldRef| match on_drive(state, at).and_then(|holding| holding.restore(at.id, now_ms())) {
        Ok(path) => {
            if let Some(loaded) = state.lock().as_mut() {
                loaded.stale = true;
                if let Some(node) = loaded.moved.remove(&at) {
                    loaded.index.mark_back(node);
                }
            }
            RestoreResult::Restored { at, path: path.to_string_lossy().into_owned() }
        }
        Err(error) => RestoreResult::Blocked {
            at,
            why: match error {
                HoldError::Exists => "Something is there now, so it was not put back. \
                    Move or rename what is there, then try again."
                    .into(),
                HoldError::Gone => "It is no longer in the holding area.".into(),
                other => other.to_string(),
            },
        },
    };
    Ok(items.into_iter().map(restore).collect())
}

/// Deletes exactly these held items for good.
pub fn empty_holding(state: &AppState, items: Vec<HeldRef>) -> Result<Vec<EmptyResult>, AppError> {
    if state.elevated {
        return Err(AppError::Elevated);
    }
    let _holding = state.lock_holding();
    let empty = |at: HeldRef| match on_drive(state, at).and_then(|holding| holding.empty(at.id, now_ms())) {
        Ok(()) => {
            if let Some(loaded) = state.lock().as_mut() {
                loaded.stale = true;
            }
            EmptyResult::Emptied { at }
        }
        Err(error) => EmptyResult::Failed {
            at,
            why: match error {
                HoldError::InUse(_) => "Windows would not delete all of it: a program is using something inside it. \
                    Memoger finishes the job the next time it opens the holding area."
                    .into(),
                other => other.to_string(),
            },
        },
    };
    Ok(items.into_iter().map(empty).collect())
}

fn on_drive(state: &AppState, at: HeldRef) -> Result<Holding, HoldError> {
    state.holding_on(at.drive).ok_or(HoldError::UnknownId)
}

/// Where Windows itself removes a kept thing properly.
pub fn place_target(place: Place) -> &'static str {
    match place {
        Place::InstalledApps => "ms-settings:appsfeatures",
        Place::Storage => "ms-settings:storagesense",
        Place::RecycleBin => "shell:RecycleBinFolder",
    }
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
    use memoger_core::fixtures::{find, judged_index, sample_index};
    use memoger_core::query::{Filter, Scope, Sort};
    use memoger_core::rules::Verdict;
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

    /// A whole-drive scan of the sample drive, kept in `dir` as taken at `at_ms`.
    fn remembered(dir: &std::path::Path, at_ms: i64) -> (AppState, u32) {
        let state = AppState::saving_in(Some(dir.join("scans")));
        let drive = Drive { letter: 'C', label: "Main".into(), total: 1000, free: 1 };
        let index = sample_index(NOW);
        let history = remember(&state, &index, &drive, at_ms);
        let scan = state.load_with(index, r"C:\".into(), true, history);
        (state, scan)
    }

    #[test]
    fn a_whole_drive_scan_is_kept_and_later_ones_can_look_back_at_it() {
        const DAY: i64 = 86_400_000;
        let t = tempfile::tempdir().unwrap();
        let (first, scan) = remembered(t.path(), NOW);
        let summary = get_summary(&first).unwrap();
        assert_eq!((summary.earlier, summary.not_saved), (vec![], None));
        let grew = |since| Query { scope: Scope::Grew { since }, ..files_query() };
        assert!(matches!(query_rows(&first, scan, grew(NOW)), Err(AppError::NotFound)), "not with itself");

        let (second, scan) = remembered(t.path(), NOW + DAY);
        assert_eq!(get_summary(&second).unwrap().earlier, vec![NOW]);
        assert_eq!(query_rows(&second, scan, grew(NOW)).unwrap().total, 0, "nothing grew");
        assert!(matches!(query_rows(&second, scan, grew(NOW - DAY)), Err(AppError::NotFound)));
    }

    #[test]
    fn a_scan_that_cannot_be_kept_is_a_notice_and_still_loads() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("scans"), "a file, not a folder").unwrap();
        let (state, scan) = remembered(t.path(), NOW);
        assert!(get_summary(&state).unwrap().not_saved.is_some());
        assert_eq!(query_rows(&state, scan, files_query()).unwrap().total, 5);
    }

    #[test]
    fn a_scan_of_one_folder_is_not_kept() {
        let (_t, mut state, first) = real_scan();
        let dir = tempfile::tempdir().unwrap();
        state.scans = Some(dir.path().join("scans"));
        start_scan(&state, ScanRoot::Folder { item: child(&state, first, "sub") }, &mut quiet()).unwrap();
        let summary = get_summary(&state).unwrap();
        assert_eq!((summary.earlier, summary.not_saved), (vec![], None));
        assert!(!dir.path().join("scans").exists());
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

    // Verdicts, the removal list and the holding area.

    /// The judged drive as scan 1. Nothing in it exists on this PC.
    fn judged() -> (AppState, u32) {
        let state = AppState::for_tests(r"C:\no such folder\Held".into());
        let scan = state.load(judged_index(NOW), r"C:\".into(), true);
        (state, scan)
    }

    fn judged_node(path: &str) -> u32 {
        find(&judged_index(NOW), path).0
    }

    struct Real {
        tmp: tempfile::TempDir,
        state: AppState,
        scan: u32,
    }

    /// A project with its proof on the real drive, scanned, with a holding area beside it.
    fn real() -> Real {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join(r"work\app");
        std::fs::create_dir_all(app.join(r"node_modules\x")).unwrap();
        std::fs::create_dir_all(app.join("src")).unwrap();
        for (name, bytes) in [("package.json", 2), ("pnpm-lock.yaml", 3), (r"src\main.ts", 10), (r"node_modules\x\index.js", 100)] {
            std::fs::write(app.join(name), vec![7u8; bytes]).unwrap();
        }
        let root = tmp.path().join("work");
        let index = scan(&root, Classifier::new(vec![]), &[], &ScanOptions::default(), &AtomicBool::new(false), &mut |_, _| {})
            .unwrap();
        let state = AppState::for_tests(tmp.path().join("Held"));
        let scan = state.load(index, root, false);
        Real { tmp, state, scan }
    }

    impl Real {
        fn at(&self, below: &str) -> PathBuf {
            self.tmp.path().join("work").join(below)
        }

        fn node(&self, below: &str) -> u32 {
            let guard = self.state.lock();
            let index = &guard.as_ref().unwrap().index;
            (0..index.len() as u32).find(|&id| index.path(NodeId(id)) == Some(self.at(below))).unwrap()
        }

        fn remove(&self, below: &[&str]) -> Vec<RemovalResult> {
            let nodes = below.iter().map(|path| self.node(path)).collect();
            let mut told = 0;
            let done = remove_items(&self.state, self.scan, nodes, &mut |_| told += 1).unwrap();
            assert_eq!(told, done.len());
            done
        }

        fn safe_rows(&self) -> usize {
            let query = Query { scope: Scope::Roots { verdict: Verdict::Safe }, ..files_query() };
            query_rows(&self.state, self.scan, query).unwrap().total
        }
    }

    fn held_refs(done: &[RemovalResult]) -> Vec<HeldRef> {
        done.iter()
            .map(|result| match result {
                RemovalResult::Moved { held, .. } => *held,
                other => panic!("not moved: {other:?}"),
            })
            .collect()
    }

    #[test]
    fn item_detail_carries_the_explanation() {
        let (s, scan) = judged();
        let detail = get_item(&s, ItemRef { scan, node: judged_node(r"C:\code\app\node_modules") }).unwrap();
        assert_eq!(detail.explanation.verdict, Verdict::Safe);
        assert!(!detail.explanation.proof.is_empty());
    }

    #[test]
    fn review_sorts_items_and_totals_frees_together() {
        let (s, scan) = judged();
        let paths = [r"C:\code\app\node_modules\x\index.js", r"C:\code\app\node_modules", r"C:\code\app\src\main.ts", r"C:\Windows\notepad.exe"];
        let review = review_removal(&s, scan, paths.map(judged_node).to_vec()).unwrap();
        let shown = |lines: &[RemovalLine]| lines.iter().map(|line| line.path.clone()).collect::<Vec<_>>();
        assert_eq!(shown(&review.safe), [paths[1]]);
        assert_eq!(shown(&review.review), [paths[2]]);
        let mut refused = shown(&review.refused);
        refused.sort();
        assert_eq!(refused, [paths[3], paths[0]]);
        assert!(review.refused.iter().all(|line| line.explanation.cannot_remove.is_some()));
        let inside = review.refused.iter().find(|line| line.path == paths[0]).unwrap();
        assert_eq!(inside.explanation.cannot_remove.as_deref(), Some("Already included with node_modules."));
        assert_eq!(review.frees, 110);
        assert!(matches!(review_removal(&s, scan, vec![9_999]), Err(AppError::NotFound)));
    }

    #[test]
    fn an_item_inside_a_refused_one_stands_on_its_own() {
        let (s, scan) = judged();
        let nodes = [r"C:\", r"C:\code\app\node_modules"].map(judged_node).to_vec();
        let review = review_removal(&s, scan, nodes).unwrap();
        assert_eq!((review.safe.len(), review.refused.len(), review.frees), (1, 1, 100));
    }

    #[test]
    fn review_changes_nothing() {
        let r = real();
        let nodes = vec![r.node(r"app\node_modules"), r.node(r"app\src")];
        let review = review_removal(&r.state, r.scan, nodes).unwrap();
        assert_eq!((review.safe.len(), review.review.len()), (1, 1));
        assert_eq!(review.holding, r.tmp.path().join("Held").to_string_lossy());
        assert!(r.at(r"app\node_modules\x\index.js").exists() && r.at(r"app\src\main.ts").exists());
        assert!(!r.tmp.path().join("Held").exists());
        assert!(!get_summary(&r.state).unwrap().stale);
    }

    #[test]
    fn removal_checks_the_scan_and_the_ids() {
        let r = real();
        assert!(matches!(review_removal(&r.state, 99, vec![1]), Err(AppError::StaleScan)));
        assert!(matches!(remove_items(&r.state, 99, vec![1], &mut |_| ()), Err(AppError::StaleScan)));
        assert!(matches!(remove_items(&r.state, r.scan, vec![1, 9_999], &mut |_| ()), Err(AppError::NotFound)));
        assert!(!r.tmp.path().join("Held").exists());
        assert!(!r.state.scanning.load(Ordering::SeqCst), "the mark is cleared after a refusal");
    }

    #[test]
    fn removal_is_refused_while_a_scan_runs() {
        let r = real();
        r.state.scanning.store(true, Ordering::SeqCst);
        let node = r.node(r"app\node_modules");
        assert!(matches!(remove_items(&r.state, r.scan, vec![node], &mut |_| ()), Err(AppError::ScanRunning)));
        assert!(r.at(r"app\node_modules").exists());
        assert!(r.state.scanning.load(Ordering::SeqCst), "the scan's own mark is left alone");
    }

    #[test]
    fn removal_is_off_when_elevated() {
        let mut r = real();
        assert!(!get_summary(&r.state).unwrap().elevated);
        r.state.elevated = true;
        let node = r.node(r"app\node_modules");
        assert!(matches!(remove_items(&r.state, r.scan, vec![node], &mut |_| ()), Err(AppError::Elevated)));
        assert!(r.at(r"app\node_modules").exists());
        assert!(get_summary(&r.state).unwrap().elevated);
    }

    #[test]
    fn every_way_to_change_the_drive_is_off_when_elevated() {
        let mut r = real();
        let refs = held_refs(&r.remove(&[r"app\node_modules"]));
        r.state.elevated = true;
        let held = r.tmp.path().join(r"Held\items\1\node_modules");
        assert!(matches!(restore_items(&r.state, refs.clone()), Err(AppError::Elevated)));
        assert!(matches!(empty_holding(&r.state, refs), Err(AppError::Elevated)));
        assert!(held.exists() && !r.at(r"app\node_modules").exists());
    }

    #[test]
    fn listing_the_holding_area_as_administrator_settles_nothing() {
        // Settling finishes a deletion that was interrupted: that is a change to the drive.
        let mut r = real();
        r.remove(&[r"app\node_modules", r"app\src"]);
        let journal = r.tmp.path().join(r"Held\journal.jsonl");
        let mut text = std::fs::read_to_string(&journal).unwrap();
        text.push_str("{\"op\":\"emptying\",\"id\":1,\"at\":5}\n");
        std::fs::write(&journal, &text).unwrap();
        r.state.elevated = true;
        let list = list_held(&r.state);
        assert_eq!((list.items.len(), list.settled.len(), list.unusable.len()), (1, 0, 0));
        assert!(r.tmp.path().join(r"Held\items\1\node_modules").exists());
        assert_eq!(std::fs::read_to_string(&journal).unwrap(), text);
        r.state.elevated = false;
        assert_eq!(list_held(&r.state).settled.len(), 1);
    }

    // Duplicates and the goal.

    /// `real`, with two files of the same contents beside the project.
    fn with_copies() -> Real {
        let mut r = real();
        for name in ["one.bin", "two.bin"] {
            std::fs::write(r.at(name), vec![9u8; 200_000]).unwrap();
        }
        let root = r.tmp.path().join("work");
        let index = scan(&root, Classifier::new(vec![]), &[], &ScanOptions::default(), &AtomicBool::new(false), &mut |_, _| {});
        r.scan = r.state.load(index.unwrap(), root, false);
        r
    }

    fn sets(r: &Real) -> Vec<memoger_core::query::CopiesRow> {
        let page = query_rows(&r.state, r.scan, Query { scope: Scope::Duplicates, ..files_query() }).unwrap();
        page.rows
            .into_iter()
            .map(|row| match row {
                memoger_core::query::Row::Copies(set) => set,
                _ => panic!("expected a set"),
            })
            .collect()
    }

    #[test]
    fn duplicates_are_found_listed_protected_and_forgotten() {
        let r = with_copies();
        assert!(sets(&r).is_empty(), "nothing before it is asked for");
        let found = find_duplicates(&r.state, r.scan, 100_000, &|_| ()).unwrap();
        assert_eq!((found.sets, found.unread), (1, 0));
        let set = &sets(&r)[0];
        assert_eq!((set.size, set.copies.len()), (200_000, 2));
        assert_eq!(set.copies[0].path, r.at("one.bin").to_string_lossy());
        assert_eq!(set.copies[0].nodes, [NodeId(r.node("one.bin"))]);
        assert_eq!(set.copies[0].inside, [NodeId(0)]);

        let both = vec![r.node("one.bin"), r.node("two.bin")];
        let review = review_removal(&r.state, r.scan, both.clone()).unwrap();
        assert_eq!((review.review.len(), review.refused.len(), review.frees), (0, 2, 0));
        assert!(review.refused[0].explanation.cannot_remove.as_ref().unwrap().contains("every copy"));
        let done = remove_items(&r.state, r.scan, both.clone(), &mut |_| ()).unwrap();
        assert!(done.iter().all(|result| matches!(result, RemovalResult::Refused { .. })), "{done:?}");

        forget_duplicates(&r.state, r.scan).unwrap();
        assert!(sets(&r).is_empty());
        assert_eq!(review_removal(&r.state, r.scan, both.clone()).unwrap().review.len(), 2);
        assert_eq!(held_refs(&remove_items(&r.state, r.scan, both, &mut |_| ()).unwrap()).len(), 2);
    }

    #[test]
    fn a_set_with_one_copy_left_is_no_longer_listed_but_still_protected() {
        let r = with_copies();
        find_duplicates(&r.state, r.scan, 1, &|_| ()).unwrap();
        r.remove(&["one.bin"]);
        assert!(sets(&r).is_empty());
        // Searching again does not forget: the copy that is held can still be deleted for good.
        find_duplicates(&r.state, r.scan, 1, &|_| ()).unwrap();
        assert!(matches!(&r.remove(&["two.bin"])[..], [RemovalResult::Refused { .. }]));
    }

    #[test]
    fn an_item_inside_one_that_may_not_go_stands_on_its_own() {
        let r = with_copies();
        std::fs::create_dir(r.at("in")).unwrap();
        for (from, to) in [("one.bin", r"in\one.bin"), (r"app\src\main.ts", r"in\main.ts")] {
            std::fs::rename(r.at(from), r.at(to)).unwrap();
        }
        let root = r.tmp.path().join("work");
        let index = scan(&root, Classifier::new(vec![]), &[], &ScanOptions::default(), &AtomicBool::new(false), &mut |_, _| {});
        let r = Real { scan: r.state.load(index.unwrap(), root, false), ..r };
        find_duplicates(&r.state, r.scan, 1, &|_| ()).unwrap();
        let review = review_removal(&r.state, r.scan, ["in", r"in\main.ts", "two.bin"].map(|path| r.node(path)).to_vec()).unwrap();
        assert_eq!((review.review.len(), review.refused.len()), (1, 2));
        assert_eq!(review.review[0].info.name, "main.ts");
    }

    #[test]
    fn a_search_keeps_to_its_scan_and_never_overlaps_one() {
        let r = with_copies();
        assert!(matches!(find_duplicates(&r.state, 99, 1, &|_| ()), Err(AppError::StaleScan)));
        assert!(matches!(forget_duplicates(&r.state, 99), Err(AppError::StaleScan)));
        r.state.scanning.store(true, Ordering::SeqCst);
        assert!(matches!(find_duplicates(&r.state, r.scan, 1, &|_| ()), Err(AppError::ScanRunning)));
        r.state.scanning.store(false, Ordering::SeqCst);

        // While it reads, the lists answer, a removal does not start, and Cancel stops it.
        let state = &r.state;
        let (one, listed) = (r.node("one.bin"), std::sync::atomic::AtomicUsize::new(0));
        let result = find_duplicates(state, r.scan, 1, &|_| {
            listed.store(query_rows(state, r.scan, files_query()).unwrap().total, Ordering::SeqCst);
            assert!(matches!(remove_items(state, r.scan, vec![one], &mut |_| ()), Err(AppError::ScanRunning)));
            cancel_scan(state);
        });
        assert!(matches!(result, Err(AppError::Cancelled)));
        assert!(listed.load(Ordering::SeqCst) > 0);
        assert!(sets(&r).is_empty());
        assert!(!r.state.scanning.load(Ordering::SeqCst));
    }

    #[test]
    fn looking_as_administrator_waits_for_nothing_to_run_and_declining_changes_nothing() {
        let mut r = real();
        let state = &r.state;
        // The question is only asked while nothing else can start.
        let asked = look_as_administrator(state, || {
            assert!(matches!(remove_items(state, r.scan, vec![1], &mut |_| ()), Err(AppError::ScanRunning)));
            Ok(false)
        });
        assert!(!asked.unwrap());
        assert!(!state.scanning.load(Ordering::SeqCst));
        assert_eq!(get_summary(state).unwrap().scan, r.scan);
        assert!(matches!(look_as_administrator(state, || Err(std::io::Error::other("no"))), Err(AppError::Io { .. })));

        let never = || -> std::io::Result<bool> { panic!("asked") };
        state.scanning.store(true, Ordering::SeqCst);
        assert!(matches!(look_as_administrator(state, never), Err(AppError::ScanRunning)));
        state.scanning.store(false, Ordering::SeqCst);
        r.state.elevated = true;
        assert!(matches!(look_as_administrator(&r.state, never), Err(AppError::Elevated)));
        assert!(list_held(&r.state).elevated);
        r.state.elevated = false;
        // After a yes the window is about to close: nothing may start any more.
        assert!(look_as_administrator(&r.state, || Ok(true)).unwrap());
        assert!(r.state.scanning.load(Ordering::SeqCst));
        assert!(r.state.holding.try_lock().is_err());
    }

    #[test]
    fn a_goal_is_planned_from_what_the_review_would_move() {
        let (s, scan) = judged();
        let nodes = vec![judged_node(r"C:\code\app\src"), judged_node(r"C:\Windows")];
        let plan = plan_goal(&s, scan, nodes.clone(), 50).unwrap();
        let added: Vec<u32> = plan.add.iter().map(|item| item.info.id.0).collect();
        assert_eq!(added, [judged_node(r"C:\code\app\node_modules")]);
        assert_eq!((plan.listed, plan.total, plan.short), (10, 110, 0));
        assert!(plan.add[0].path.ends_with("node_modules"));
        // The same figure as the review of the list with what was added.
        let review = review_removal(&s, scan, nodes.into_iter().chain(added).collect()).unwrap();
        assert_eq!(review.frees, plan.total);
        assert_eq!(plan_goal(&s, scan, vec![], 1_000).unwrap().short, 900);
        assert!(matches!(plan_goal(&s, 99, vec![], 1), Err(AppError::StaleScan)));
        assert!(matches!(plan_goal(&s, scan, vec![9_999], 1), Err(AppError::NotFound)));
    }

    #[test]
    fn remove_then_restore_brings_the_row_back() {
        let r = real();
        assert_eq!(r.safe_rows(), 1);
        let refs = held_refs(&r.remove(&[r"app\node_modules"]));
        assert_eq!(refs[0].drive, 'T');
        assert!(get_summary(&r.state).unwrap().stale);
        assert_eq!(r.safe_rows(), 0);
        let list = list_held(&r.state);
        assert_eq!((list.items.len(), list.items[0].at, list.unusable.len()), (1, refs[0], 0));
        assert_eq!((list.size, list.frees), (list.items[0].item.size, list.items[0].item.frees));

        let back = restore_items(&r.state, refs).unwrap();
        assert!(matches!(&back[..], [RestoreResult::Restored { path, .. }] if *path == r.at(r"app\node_modules").to_string_lossy()));
        assert!(r.at(r"app\node_modules\x\index.js").exists());
        assert_eq!(r.safe_rows(), 1);
        assert!(list_held(&r.state).items.is_empty());
    }

    #[test]
    fn restore_is_blocked_when_the_place_is_taken() {
        let r = real();
        let refs = held_refs(&r.remove(&[r"app\node_modules"]));
        std::fs::create_dir(r.at(r"app\node_modules")).unwrap();
        let why = "Something is there now, so it was not put back. Move or rename what is there, then try again.";
        assert!(matches!(&restore_items(&r.state, refs).unwrap()[..], [RestoreResult::Blocked { why: told, .. }] if told == why));
        assert_eq!(list_held(&r.state).items.len(), 1);
        assert_eq!(r.safe_rows(), 0, "it is not listed again");
    }

    #[test]
    fn empty_deletes_for_good_and_only_what_was_chosen() {
        let r = real();
        let refs = held_refs(&r.remove(&[r"app\node_modules", r"app\src"]));
        assert!(matches!(empty_holding(&r.state, vec![refs[0]]).unwrap()[..], [EmptyResult::Emptied { at }] if at == refs[0]));
        let left = list_held(&r.state).items;
        assert_eq!((left.len(), left[0].at), (1, refs[1]));
    }

    #[test]
    fn a_held_ref_memoger_does_not_know_is_blocked() {
        let r = real();
        let unknown = "Memoger has no record of that item.";
        for (state, at) in [(&r.state, HeldRef { drive: 'T', id: 7 }), (&AppState::new(), HeldRef { drive: '#', id: 1 })] {
            assert!(matches!(&restore_items(state, vec![at]).unwrap()[..], [RestoreResult::Blocked { why, .. }] if why == unknown));
            assert!(matches!(&empty_holding(state, vec![at]).unwrap()[..], [EmptyResult::Failed { why, .. }] if why == unknown));
        }
        assert!(!r.tmp.path().join("Held").exists());
    }

    #[test]
    fn a_holding_folder_that_cannot_be_used_is_named() {
        // Otherwise the things held in it would silently be missing from the list.
        let r = real();
        std::fs::write(r.tmp.path().join("Held"), "not a folder").unwrap();
        let list = list_held(&r.state);
        assert!(list.items.is_empty());
        assert_eq!(list.unusable.len(), 1);
        assert!(list.unusable[0].starts_with(&*r.tmp.path().join("Held").to_string_lossy()), "{:?}", list.unusable);
    }

    #[test]
    fn held_things_the_journal_lost_are_named_to_the_owner() {
        let r = real();
        r.remove(&[r"app\node_modules"]);
        let held = r.tmp.path().join("Held");
        std::fs::remove_file(held.join("journal.jsonl")).unwrap();
        let list = list_held(&r.state);
        assert!(list.items.is_empty());
        assert_eq!(list.unusable.len(), 1);
        let place = held.join(r"items\1\node_modules");
        assert!(list.unusable[0].contains(&*place.to_string_lossy()), "{:?}", list.unusable);
        assert!(place.exists());
    }

    #[test]
    fn the_holding_area_is_not_listed_in_the_middle_of_a_removal() {
        // Listing settles what an interrupted run left, and a move going on looks like one.
        let r = real();
        let nodes = vec![r.node(r"app\node_modules")];
        let state = &r.state;
        std::thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::channel();
            remove_items(state, r.scan, nodes, &mut |_| {
                let tx = tx.clone();
                scope.spawn(move || tx.send(list_held(state).items.len()));
                assert!(rx.recv_timeout(std::time::Duration::from_millis(150)).is_err(), "listed during a removal");
            })
            .unwrap();
            assert_eq!(rx.recv().unwrap(), 1);
        });
    }

    #[test]
    fn every_place_is_a_fixed_target() {
        assert_eq!(place_target(Place::InstalledApps), "ms-settings:appsfeatures");
        assert_eq!(place_target(Place::Storage), "ms-settings:storagesense");
        assert_eq!(place_target(Place::RecycleBin), "shell:RecycleBinFolder");
    }

    #[test]
    fn results_reach_the_interface_tagged_by_kind() {
        use serde_json::{json, to_value};
        let at: HeldRef = serde_json::from_str(r#"{"drive":"C","id":7}"#).unwrap();
        assert_eq!(
            to_value(RemovalResult::Moved { node: 3, held: at }).unwrap(),
            json!({ "kind": "moved", "node": 3, "held": { "drive": "C", "id": 7 } })
        );
        assert_eq!(
            to_value(RestoreResult::Blocked { at, why: "x".into() }).unwrap(),
            json!({ "kind": "blocked", "at": { "drive": "C", "id": 7 }, "why": "x" })
        );
        assert_eq!(to_value(AppError::Elevated).unwrap(), json!({ "kind": "elevated" }));
    }
}
