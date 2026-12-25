//! Scans a drive and times every smart view on it. Prints counts and times, never a name.
//!
//!     cargo run -p memoger-core --release --example views -- C:\
//!
//! With a file name after the drive it also searches for duplicates, which reads contents, and
//! writes what it found there: set, size, "last opened" at the scan (Unix ms), path.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use memoger_core::detect::{classifier, shared_stores};
use memoger_core::duplicates::{candidates, find};
use memoger_core::goal::plan;
use memoger_core::index::NodeId;
use memoger_core::query::{Filter, Query, QueryEngine, Row, Scope, Sort};
use memoger_core::rules::Verdict;
use memoger_core::scan::{ScanOptions, scan};
use memoger_core::snapshot::{Snapshot, Taken, grew, save};
use memoger_core::zone::Env;

fn main() {
    let root = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| r"C:\".into()));
    let env = Env::from_process();
    let opts = ScanOptions::default();
    let now = opts.now_ms;
    let mut started = Instant::now();
    let mut lap = |what: &str| {
        println!("{:>9.2?}  {what}", started.elapsed());
        started = Instant::now();
    };
    let index = scan(&root, classifier(&env), &shared_stores(&env), &opts, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    lap(&format!("scan with verdicts, {} items", index.len()));

    let taken = Taken { at_ms: now, letter: 'C', label: String::new(), total: 0, elevated: false };
    let saved = Snapshot::of(&index, taken);
    let dir = tempfile::tempdir().unwrap();
    save(dir.path(), &saved).unwrap();
    let size: u64 = std::fs::read_dir(dir.path()).unwrap().map(|file| file.unwrap().metadata().unwrap().len()).sum();
    lap(&format!("saved, {size} bytes"));
    lap(&format!("what grew since just now: {}", grew(&index, &saved).len()));

    let mut engine = QueryEngine::new();
    let mut ask = |scope: Scope| {
        let filter = Filter::default();
        engine.run(&index, &Query { scope, filter, sort: Sort::Size, descending: true, offset: 0, limit: 200 }, now)
    };
    let page = ask(Scope::Roots { verdict: Verdict::Safe });
    lap(&format!("safe to remove: {} rows", page.total));
    let page = ask(Scope::Untouched { min_size: 1 << 30, days: 365 });
    lap(&format!("untouched: {} rows", page.total));
    let page = ask(Scope::Projects { idle_days: None });
    lap(&format!("projects: {} rows", page.total));
    if let Some(Row::Project(project)) = page.rows.first() {
        ask(Scope::ProjectFolders { project: project.id });
        lap("the folders of one project");
    }
    for gb in [1u64, 50, 100_000] {
        let plan = plan(&index, &[], gb << 30, now);
        let frees = |id: &NodeId| index.info(*id).map_or(0, |info| info.frees);
        let small = plan.add.iter().filter(|id| frees(id) < 1 << 20);
        let shared = plan.shared.as_ref().map(|shared| (shared.items.len(), shared.frees >> 20));
        lap(&format!(
            "goal of {gb} GB: {} items free {} MB, {} of them under 1 MB each with {} MB; shared (items, MB) {shared:?}; {} suggestions",
            plan.add.len(),
            plan.total >> 20,
            small.clone().count(),
            small.map(frees).sum::<u64>() >> 20,
            plan.review.len(),
        ));
    }

    let Some(report) = std::env::args().nth(2) else { return };
    let files = candidates(&index, 10 << 20);
    lap(&format!("duplicates: {} files to compare", files.len()));
    let whole = AtomicU64::new(0);
    let found = find(files, &AtomicBool::new(false), &|progress| {
        whole.fetch_max(progress.of_bytes, Ordering::Relaxed);
    })
    .unwrap();
    lap(&format!(
        "duplicates: {} sets free up to {} MB; {} MB read whole; {} not compared; {} dates may move",
        found.sets.len(),
        found.sets.iter().map(|set| set.frees(&index)).sum::<u64>() >> 20,
        whole.into_inner() >> 20,
        found.unread,
        found.dates_may_move,
    ));
    let mut lines = String::new();
    for (at, set) in found.sets.iter().enumerate() {
        for name in set.copies.iter().flat_map(|copy| &copy.names) {
            let opened = index.info(*name).unwrap().accessed_ms;
            lines += &format!("{at}\t{}\t{opened}\t{}\n", set.size, index.path(*name).unwrap().display());
        }
    }
    std::fs::write(report, lines).unwrap();
}
