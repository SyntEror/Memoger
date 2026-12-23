//! The scan: walk every folder under a root, in parallel, and build the index.
//!
//! Worker threads only read directory listings. One collector (the calling thread) owns the
//! index builder, so the index needs no locks and progress is reported from one place.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::index::{Index, IndexBuilder, NodeId, Totals};
use crate::winfs::{RawEntry, read_dir_raw};
use crate::zone::Classifier;

pub struct ScanOptions {
    pub threads: usize,
    /// The shortest time between two progress reports.
    pub progress_every: Duration,
}

impl Default for ScanOptions {
    fn default() -> Self {
        ScanOptions {
            threads: std::thread::available_parallelism().map_or(4, |n| n.get()),
            progress_every: Duration::from_millis(200),
        }
    }
}

#[derive(Debug)]
pub enum ScanError {
    Cancelled,
    /// The root itself could not be listed. A folder below the root that cannot be listed
    /// is not an error: it is recorded and shows up as unaccounted.
    RootUnreadable(io::Error),
}

/// A function that lists one folder. It may borrow from its caller.
pub type DirReader<'a> = dyn Fn(&Path) -> io::Result<Vec<RawEntry>> + Sync + 'a;

/// Scans `root`. `on_progress` gets the running totals and the folder just read.
/// Setting `cancel` stops the scan with `ScanError::Cancelled`.
pub fn scan(
    root: &Path,
    classifier: Classifier,
    shared_stores: &[PathBuf],
    opts: &ScanOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(&Totals, &Path),
) -> Result<Index, ScanError> {
    scan_with(&read_dir_raw, root, classifier, shared_stores, opts, cancel, on_progress)
}

/// Same as `scan` with the directory reader supplied.
// ponytail: directory walk; reading the NTFS master file table is the upgrade if this is too
// slow, and needs administrator rights
pub fn scan_with(
    reader: &DirReader<'_>,
    root: &Path,
    classifier: Classifier,
    shared_stores: &[PathBuf],
    opts: &ScanOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(&Totals, &Path),
) -> Result<Index, ScanError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(ScanError::Cancelled);
    }
    let root = if root.is_absolute() { root.to_path_buf() } else { std::path::absolute(root).map_err(ScanError::RootUnreadable)? };
    let first = reader(&root).map_err(ScanError::RootUnreadable)?;
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(opts.threads.max(1))
        .build()
        .map_err(|e| ScanError::RootUnreadable(io::Error::other(e)))?;

    let mut builder = IndexBuilder::new(root.clone(), classifier);
    let (tx, rx) = mpsc::channel::<(NodeId, PathBuf, io::Result<Vec<RawEntry>>)>();
    let mut cancelled = false;

    // The closure runs on this thread; only the spawned reads run on the pool.
    pool.in_place_scope(|scope| {
        let read_later = |dir: NodeId, path: PathBuf| {
            let tx = tx.clone();
            scope.spawn(move |_| {
                if !cancel.load(Ordering::Relaxed) {
                    let listing = reader(&path);
                    let _ = tx.send((dir, path, listing));
                }
            });
        };

        // Folders handed to the pool whose listing has not come back yet.
        let mut waiting = 0usize;
        let root_id = builder.root();
        for (dir, path) in builder.add_listing(root_id, first) {
            read_later(dir, path);
            waiting += 1;
        }
        on_progress(&builder.totals(), &root);
        let mut reported = Instant::now();

        while waiting > 0 {
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                return;
            }
            // The timeout only bounds how long a cancel can go unnoticed.
            let Ok((dir, path, listing)) = rx.recv_timeout(Duration::from_millis(50)) else { continue };
            waiting -= 1;
            match listing {
                Ok(entries) => {
                    for (child, child_path) in builder.add_listing(dir, entries) {
                        read_later(child, child_path);
                        waiting += 1;
                    }
                }
                // Access denied, or the folder vanished since its parent was listed.
                Err(_) => builder.mark_unreadable(dir),
            }
            if reported.elapsed() >= opts.progress_every {
                on_progress(&builder.totals(), &path);
                reported = Instant::now();
            }
        }
    });

    if cancelled {
        return Err(ScanError::Cancelled);
    }
    on_progress(&builder.totals(), &root);
    Ok(builder.finish(shared_stores))
}
