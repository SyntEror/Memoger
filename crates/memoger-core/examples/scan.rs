//! Command-line scan with timings.
//!
//!     cargo run -p memoger-core --release --example scan -- C:\

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use memoger_core::category::Category;
use memoger_core::detect::{classifier, shared_stores};
use memoger_core::index::{Index, NodeId};
use memoger_core::rules::{RuleId, Verdict};
use memoger_core::scan::{ScanOptions, scan};
use memoger_core::zone::Env;

fn main() {
    let root = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    let env = Env::from_process();
    let started = Instant::now();
    let classifier = classifier(&env);
    println!("known locations detected in {:.2?}", started.elapsed());

    let mut first_progress = None;
    let mut reports = 0u32;
    let scanned = scan(
        &root,
        classifier,
        &shared_stores(&env),
        &ScanOptions::default(),
        &AtomicBool::new(false),
        &mut |_, _| {
            first_progress.get_or_insert_with(|| started.elapsed());
            reports += 1;
        },
    );
    let index = scanned.unwrap_or_else(|e| {
        eprintln!("scan failed: {e:?}");
        std::process::exit(1);
    });
    let total_time = started.elapsed();

    let totals = index.totals();
    let gb = |bytes: u64| bytes as f64 / (1u64 << 30) as f64;
    println!(
        "first progress after {:.2?}, finished after {:.2?} ({reports} progress reports)",
        first_progress.unwrap_or_default(),
        total_time
    );
    println!(
        "{} files, {} folders, {:.2} GB on disk, {} unreadable folders",
        totals.files,
        totals.dirs,
        gb(totals.disk_bytes),
        index.unreadable().len()
    );
    for category in Category::ALL {
        println!("  {:<12} {:>10.2} GB", format!("{category:?}"), gb(totals.category_bytes[category.index()]));
    }
    let mut top = totals.top_level;
    top.sort_by(|a, b| b.1.cmp(&a.1));
    println!("largest at the top level:");
    for (name, bytes) in top.iter().take(8) {
        println!("  {:>10.2} GB  {name}", gb(*bytes));
    }

    // Bytes and files per rule, and the largest things each verdict covers whole.
    let mut by_rule = [(0u64, 0u64); RuleId::ALL.len()];
    for id in index.files() {
        let slot = &mut by_rule[index.rule(id).unwrap_or(RuleId::Default) as usize];
        *slot = (slot.0 + index.info(id).map_or(0, |info| info.disk_size), slot.1 + 1);
    }
    for verdict in [Verdict::Safe, Verdict::Review, Verdict::Keep] {
        let rules = RuleId::ALL.iter().filter(|rule| rule.verdict() == verdict);
        let (bytes, files) = rules.clone().fold((0, 0), |sum, rule| {
            let (bytes, files) = by_rule[*rule as usize];
            (sum.0 + bytes, sum.1 + files)
        });
        println!("{verdict:?}: {:.2} GB in {files} files", gb(bytes));
        for rule in rules.filter(|rule| by_rule[**rule as usize].1 > 0) {
            let (bytes, files) = by_rule[*rule as usize];
            println!("  {:<18} {:>10.2} GB {files:>9} files", format!("{rule:?}"), gb(bytes));
        }
        if verdict == Verdict::Safe {
            let mut whole = Vec::new();
            topmost_safe(&index, index.root(), &mut whole);
            whole.sort_by_key(|(bytes, _)| std::cmp::Reverse(*bytes));
            for (bytes, id) in whole.iter().take(12) {
                let path = index.path(*id).unwrap_or_default();
                println!("  {:>10.2} GB  {:?}  {}", gb(*bytes), index.rule(*id).unwrap(), path.display());
            }
        }
    }
}

/// Every Safe item that is not inside another Safe item.
fn topmost_safe(index: &Index, id: NodeId, found: &mut Vec<(u64, NodeId)>) {
    if index.rule(id).is_some_and(|rule| rule.verdict() == Verdict::Safe) {
        found.push((index.info(id).map_or(0, |info| info.disk_size), id));
        return;
    }
    for child in index.children(id) {
        topmost_safe(index, *child, found);
    }
}
