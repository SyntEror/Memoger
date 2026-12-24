//! The scan: walk every folder under a root, in parallel, and build the index.
//!
//! Worker threads only read directory listings. One collector (the calling thread) owns the
//! index builder, so the index needs no locks and progress is reported from one place.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::index::{Index, IndexBuilder, Inherited, NodeId, Totals};
use crate::rules::is_cache_tag;
use crate::winfs::{RawEntry, read_dir_raw};
use crate::zone::Classifier;

pub struct ScanOptions {
    pub threads: usize,
    /// The shortest time between two progress reports.
    pub progress_every: Duration,
    /// For a scan of one folder of an earlier scan: what that scan knew about the folder.
    pub above: Option<Inherited>,
    /// The time verdicts are given at: "untouched for seven days" counts back from here.
    pub now_ms: i64,
}

impl Default for ScanOptions {
    fn default() -> Self {
        ScanOptions {
            threads: std::thread::available_parallelism().map_or(4, |n| n.get()),
            progress_every: Duration::from_millis(200),
            above: None,
            now_ms: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as i64),
        }
    }
}

/// A file whose bytes are not on this disk: opening it would download it.
const NOT_ON_DISK: u32 = 0x1000 | 0x4_0000 | 0x40_0000; // OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS

/// True when the folder holds a CACHEDIR.TAG file that starts with the standard signature.
/// These 43 bytes are the only file content the scanner ever reads.
fn holds_cache_tag(dir: &Path, entries: &[RawEntry]) -> bool {
    let tag = entries.iter().find(|e| e.name.eq_ignore_ascii_case("CACHEDIR.TAG"));
    let Some(tag) = tag.filter(|e| !e.is_dir() && !e.is_link() && e.attributes & NOT_ON_DISK == 0) else {
        return false;
    };
    let mut head = Vec::with_capacity(43);
    let read = std::fs::File::open(dir.join(&tag.name)).and_then(|file| file.take(43).read_to_end(&mut head));
    read.is_ok() && is_cache_tag(&head)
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

    let mut builder = match &opts.above {
        Some(above) => IndexBuilder::inheriting(root.clone(), classifier, above.clone()),
        None => IndexBuilder::new(root.clone(), classifier),
    };
    let mut cancelled = false;

    // The closure runs on this thread; only the spawned reads run on the pool.
    pool.in_place_scope(|scope| {
        // Bounded, so readers wait when they get ahead of the collector instead of piling
        // listings up in memory. The receiver lives in this closure: when a cancel returns
        // from it, waiting readers see the channel close and stop.
        let (tx, rx) = mpsc::sync_channel::<(NodeId, PathBuf, io::Result<Vec<RawEntry>>, bool)>(1024);
        let read_later = |dir: NodeId, path: PathBuf| {
            let tx = tx.clone();
            scope.spawn(move |_| {
                if !cancel.load(Ordering::Relaxed) {
                    let listing = reader(&path);
                    let tagged = listing.as_ref().is_ok_and(|entries| holds_cache_tag(&path, entries));
                    let _ = tx.send((dir, path, listing, tagged));
                }
            });
        };

        // Folders handed to the pool whose listing has not come back yet.
        let mut waiting = 0usize;
        let root_id = builder.root();
        if holds_cache_tag(&root, &first) {
            builder.mark_cache_tagged(root_id);
        }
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
            let Ok((dir, path, listing, tagged)) = rx.recv_timeout(Duration::from_millis(50)) else { continue };
            waiting -= 1;
            if tagged {
                builder.mark_cache_tagged(dir);
            }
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
    Ok(builder.finish(shared_stores, opts.now_ms))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::dir;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn cancel_mid_scan_returns_while_readers_wait_to_hand_over() {
        // Readers are instant and every folder holds 40 more, while the collector is slowed
        // by its progress callback. So the channel is full and readers are blocked on it
        // when the cancel arrives; the scan must still return.
        let calls = AtomicUsize::new(0);
        let cancel = AtomicBool::new(false);
        let reader = |path: &Path| {
            if calls.fetch_add(1, Ordering::Relaxed) == 1_500 {
                cancel.store(true, Ordering::Relaxed);
            }
            let depth = path.components().count();
            Ok(if depth < 6 { (0..40).map(|i| dir(&format!("d{i}"), 0)).collect() } else { Vec::new() })
        };
        let opts = ScanOptions { progress_every: Duration::ZERO, ..ScanOptions::default() };
        let result = scan_with(
            &reader,
            Path::new(r"C:\fake"),
            Classifier::new(vec![]),
            &[],
            &opts,
            &cancel,
            &mut |_, _| std::thread::sleep(Duration::from_millis(1)),
        );
        assert!(matches!(result, Err(ScanError::Cancelled)));
    }
}
