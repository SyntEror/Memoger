//! Command-line scan with timings.
//!
//!     cargo run -p memoger-core --release --example scan -- C:\

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use memoger_core::category::Category;
use memoger_core::detect::{detect_zones, shared_stores};
use memoger_core::scan::{ScanOptions, scan};
use memoger_core::zone::{Classifier, Env};

fn main() {
    let root = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    let env = Env::from_process();
    let started = Instant::now();
    let zones = detect_zones(&env);
    println!("{} known locations detected in {:.2?}", zones.len(), started.elapsed());

    let mut first_progress = None;
    let mut reports = 0u32;
    let scanned = scan(
        &root,
        Classifier::new(zones),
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
}
