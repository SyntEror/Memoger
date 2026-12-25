//! Files with exactly the same contents, and the rule that the last copy stays.
//!
//! This is the one part of Memoger that reads what is inside files, and it runs only when
//! asked. Contents are compared on this PC; what is kept of them is a fingerprint, for as long
//! as the search runs.
//!
//! Only Review files are compared. Files that must be kept cannot be removed here, and what is
//! in a Safe folder goes with the folder.

use std::collections::{HashMap, HashSet};
use std::fs::{File, Metadata, symlink_metadata};
use std::hash::Hash;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use rayon::prelude::*;
use serde::Serialize;

use crate::index::{Index, NodeId, NodeKind};
use crate::rules::Verdict;
use crate::winfs::{NOT_ON_DISK, literal, open_quietly, unix_ms};

/// How much of each end of a file is compared before all of it is.
const END: u64 = 64 * 1024;
/// How many files are read at a time.
const READERS: usize = 4;

/// A file to compare: every name it has in the scan, and what the scan said about it.
#[derive(Debug, Clone)]
pub struct Candidate {
    names: Vec<NodeId>,
    path: PathBuf,
    size: u64,
    modified_s: i64,
}

/// The Review files of at least `min_size` bytes that share their size with another one. Hard
/// links are one file. One with a name that is not Review, or that was moved away, is left
/// out: removing the others would not remove it.
pub fn candidates(index: &Index, min_size: u64) -> Vec<Candidate> {
    let arena = index.arena();
    let mut by_size: HashMap<u64, Vec<u32>> = HashMap::new();
    for (id, node) in arena.nodes.iter().enumerate() {
        let id = id as u32;
        let is_candidate = |name: u32| index.verdict(name) == Verdict::Review && !arena.nodes[name as usize].is_gone();
        if node.kind() != NodeKind::File || node.logical_size < min_size || !is_candidate(id) {
            continue;
        }
        let on_disk = match arena.shared.file_of(id).filter(|_| node.is_shared()) {
            None => node.disk_size > 0,
            Some(file) => {
                let names = arena.shared.names(file);
                names[0] == id
                    && names.iter().all(|&name| is_candidate(name))
                    && names.iter().any(|&name| arena.nodes[name as usize].disk_size > 0)
            }
        };
        if on_disk {
            by_size.entry(node.logical_size).or_default().push(id);
        }
    }
    let mut found: Vec<Candidate> = by_size
        .into_values()
        .filter(|ids| ids.len() > 1)
        .flatten()
        .map(|id| {
            let node = &arena.nodes[id as usize];
            let names = std::iter::once(NodeId(id)).chain(index.other_names(NodeId(id))).collect();
            Candidate { names, path: arena.path(id), size: node.logical_size, modified_s: node.modified as i64 }
        })
        .collect();
    found.sort_unstable_by_key(|candidate| candidate.names[0]);
    found
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// Files whose ends were compared, then those read whole.
    pub files: usize,
    pub of_files: usize,
    /// Bytes read of the files that are read whole. Zero of zero until that starts.
    pub bytes: u64,
    pub of_bytes: u64,
}

/// One physical file of a set.
#[derive(Debug, Clone, PartialEq)]
pub struct Copy {
    /// Every name it has in the scan.
    pub names: Vec<NodeId>,
    /// When it was last changed, as Windows keeps it (100 ns ticks), when it was read.
    modified: u64,
}

/// Files with exactly the same contents: at least two.
#[derive(Debug, Clone, PartialEq)]
pub struct Set {
    pub size: u64,
    pub copies: Vec<Copy>,
}

impl Set {
    /// What keeping one copy and removing the others gives back at most. Copies moved away
    /// earlier no longer count.
    pub fn frees(&self, index: &Index) -> u64 {
        let bytes: Vec<u64> = self.copies.iter().filter(|copy| !copy.is_gone(index)).map(|copy| copy.disk_size(index)).collect();
        bytes.iter().sum::<u64>() - bytes.iter().min().copied().unwrap_or(0)
    }
}

impl Copy {
    pub fn disk_size(&self, index: &Index) -> u64 {
        self.names.iter().map(|name| index.nodes()[name.0 as usize].disk_size).sum()
    }

    /// Every name of it was moved to the holding area.
    pub fn is_gone(&self, index: &Index) -> bool {
        self.names.iter().all(|name| index.nodes()[name.0 as usize].is_gone())
    }
}

/// What a search found. It belongs to the scan the candidates came from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Duplicates {
    pub sets: Vec<Set>,
    /// Files that could not be compared: in use, refused, changed since the scan, or no longer
    /// on the disk.
    pub unread: usize,
    /// Files Windows would only open in a way that may move their "last opened" date.
    pub dates_may_move: usize,
}

/// Opens a file for reading, and says whether its dates are sure to stay.
pub type Opener<'a> = dyn Fn(&Path) -> io::Result<(File, bool)> + Sync + 'a;

/// Compares the candidates. `None` when `cancel` was set: there are no half results.
pub fn find(candidates: Vec<Candidate>, cancel: &AtomicBool, on_progress: &(dyn Fn(Progress) + Sync)) -> Option<Duplicates> {
    find_with(&open_quietly, candidates, cancel, on_progress)
}

/// Same as `find` with the way files are opened supplied.
pub fn find_with(
    open: &Opener<'_>,
    candidates: Vec<Candidate>,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(Progress) + Sync),
) -> Option<Duplicates> {
    let search = Search {
        open,
        cancel,
        on_progress,
        files: AtomicUsize::new(0),
        of_files: AtomicUsize::new(candidates.len()),
        bytes: AtomicU64::new(0),
        of_bytes: AtomicU64::new(0),
        told: Mutex::new(Instant::now()),
        loud: Mutex::new(HashSet::new()),
    };
    let pool = rayon::ThreadPoolBuilder::new().num_threads(READERS).build().ok()?;
    let total = candidates.len();
    pool.install(|| {
        let ends = search.read_all(candidates, false);
        let alike = groups(ends, |(candidate, read)| (candidate.size, read.print));
        let left_alone: usize = total - alike.1;
        let alike: Vec<Candidate> = alike.0.into_iter().flatten().map(|(candidate, _)| candidate).collect();
        let whole = alike.len();
        search.files.store(0, Ordering::Relaxed);
        search.of_files.store(whole, Ordering::Relaxed);
        search.of_bytes.store(alike.iter().map(|candidate| candidate.size).sum(), Ordering::Relaxed);
        let read = search.read_all(alike, true);
        let same = groups(read, |(candidate, read)| (candidate.size, read.print));
        search.tell(true);
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let mut sets: Vec<Set> = same
            .0
            .into_iter()
            .map(|files| Set {
                size: files[0].0.size,
                copies: files.into_iter().map(|(file, read)| Copy { names: file.names, modified: read.modified }).collect(),
            })
            .collect();
        sets.sort_by_key(|set| set.copies[0].names[0]);
        let dates_may_move = search.loud.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).len();
        Some(Duplicates { sets, unread: left_alone + whole - same.1, dates_may_move })
    })
}

/// The groups of two or more with the same key, and how many items there were in all.
fn groups<T, K: Eq + Hash>(items: Vec<T>, key: impl Fn(&T) -> K) -> (Vec<Vec<T>>, usize) {
    let count = items.len();
    let mut by_key: HashMap<K, Vec<T>> = HashMap::new();
    for item in items {
        by_key.entry(key(&item)).or_default().push(item);
    }
    (by_key.into_values().filter(|group| group.len() > 1).collect(), count)
}

struct Fingerprint {
    print: [u8; 32],
    modified: u64,
}

struct Search<'a> {
    open: &'a Opener<'a>,
    cancel: &'a AtomicBool,
    on_progress: &'a (dyn Fn(Progress) + Sync),
    files: AtomicUsize,
    of_files: AtomicUsize,
    bytes: AtomicU64,
    of_bytes: AtomicU64,
    /// When progress was last told.
    told: Mutex<Instant>,
    /// The files whose dates may have moved.
    loud: Mutex<HashSet<PathBuf>>,
}

impl Search<'_> {
    /// Reads the files, four at a time, in the order given. Those that cannot be compared drop out.
    fn read_all(&self, files: Vec<Candidate>, whole: bool) -> Vec<(Candidate, Fingerprint)> {
        let read = |file: Candidate| {
            let read = self.read(&file, whole);
            self.files.fetch_add(1, Ordering::Relaxed);
            self.tell(false);
            Some((file, read?))
        };
        files.into_par_iter().with_max_len(1).filter_map(read).collect()
    }

    /// The fingerprint of the file, or of both its ends. `None` when it is not what the scan
    /// saw, cannot be read, or changes meanwhile.
    fn read(&self, file: &Candidate, whole: bool) -> Option<Fingerprint> {
        if self.cancel.load(Ordering::Relaxed) {
            return None;
        }
        let as_scanned = |data: &Metadata| {
            is_on_disk(data) && data.file_size() == file.size && unix_ms(data.last_write_time() as i64) / 1000 == file.modified_s
        };
        // Asked before opening: opening a file that is only in the cloud can download it.
        symlink_metadata(literal(&file.path).ok()?).ok().filter(as_scanned)?;
        let (mut content, quiet) = (self.open)(&file.path).ok()?;
        if !quiet {
            self.loud.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(file.path.clone());
        }
        let before = content.metadata().ok().filter(as_scanned)?;
        let mut print = blake3::Hasher::new();
        if whole {
            let mut buffer = vec![0u8; 1 << 20];
            loop {
                if self.cancel.load(Ordering::Relaxed) {
                    return None;
                }
                let read = content.read(&mut buffer).ok()?;
                if read == 0 {
                    break;
                }
                print.update(&buffer[..read]);
                self.bytes.fetch_add(read as u64, Ordering::Relaxed);
                self.tell(false);
            }
        } else {
            let mut end = Vec::with_capacity(END as usize);
            for from in [0, file.size.saturating_sub(END)] {
                content.seek(SeekFrom::Start(from)).ok()?;
                end.clear();
                (&mut content).take(END).read_to_end(&mut end).ok()?;
                print.update(&end);
            }
        }
        let after = content.metadata().ok()?;
        let same = (after.file_size(), after.last_write_time()) == (before.file_size(), before.last_write_time());
        same.then(|| Fingerprint { print: *print.finalize().as_bytes(), modified: before.last_write_time() })
    }

    /// Tells how far it is, at most five times a second unless it is the last word.
    fn tell(&self, last: bool) {
        let mut told = self.told.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if !last && told.elapsed() < Duration::from_millis(200) {
            return;
        }
        *told = Instant::now();
        (self.on_progress)(Progress {
            files: self.files.load(Ordering::Relaxed),
            of_files: self.of_files.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            of_bytes: self.of_bytes.load(Ordering::Relaxed),
        });
    }
}

/// A file itself, not a link, with its contents on this disk.
fn is_on_disk(data: &Metadata) -> bool {
    data.is_file() && data.file_attributes() & NOT_ON_DISK == 0
}

impl Duplicates {
    /// Keeps what an earlier search of the same scan knew and this one did not come across:
    /// one that starts at larger files, or after a copy was moved away, forgets nothing.
    pub fn keep_from(&mut self, before: Duplicates) {
        let seen: HashSet<NodeId> = self.sets.iter().flat_map(|set| &set.copies).flat_map(|copy| copy.names.clone()).collect();
        let unseen = |set: &Set| !set.copies.iter().flat_map(|copy| &copy.names).any(|name| seen.contains(name));
        self.sets.extend(before.sets.into_iter().filter(unseen));
    }

    /// For each name of a copy: `None` when it stays, otherwise the chosen items that take it
    /// (none when it was moved away earlier).
    fn takers(index: &Index, chosen: &HashSet<NodeId>, name: NodeId) -> Option<Vec<NodeId>> {
        let nodes = index.nodes();
        let mut takers = Vec::new();
        let mut at = Some(name);
        while let Some(id) = at {
            if chosen.contains(&id) {
                takers.push(id);
            }
            at = (id.0 != 0).then(|| NodeId(nodes[id.0 as usize].parent));
        }
        (!takers.is_empty() || nodes[name.0 as usize].is_gone()).then_some(takers)
    }

    /// The chosen items that take a copy away whole. `None` when a name of it stays.
    fn takers_of(index: &Index, chosen: &HashSet<NodeId>, copy: &Copy) -> Option<Vec<NodeId>> {
        let each: Option<Vec<Vec<NodeId>>> = copy.names.iter().map(|&name| Self::takers(index, chosen, name)).collect();
        each.map(|each| each.into_iter().flatten().collect())
    }

    /// The items that may not go because, with the others, they would take every copy of a set
    /// that Memoger knows of; each with why. Copies moved away earlier count as taken.
    pub fn blocked(&self, index: &Index, items: &[NodeId]) -> HashMap<NodeId, String> {
        let chosen: HashSet<NodeId> = items.iter().copied().collect();
        let mut blocked = HashMap::new();
        for set in &self.sets {
            let taken: Option<Vec<Vec<NodeId>>> = set.copies.iter().map(|copy| Self::takers_of(index, &chosen, copy)).collect();
            let Some(taken) = taken else { continue };
            // Each item is told of the copy it holds itself.
            let holds = set.copies.iter().zip(taken).flat_map(|(copy, takers)| takers.into_iter().map(move |item| (item, copy)));
            for (item, copy) in holds {
                let name = index.name(copy.names[0]);
                blocked.entry(item).or_insert_with(|| {
                    format!(
                        "This would take every copy Memoger knows of {name}. Leave one copy where it is, or choose \
                         Forget these results in Duplicates."
                    )
                });
            }
        }
        blocked
    }

    /// Just before `item` moves, as one of `items`: of every set it takes a name of, a name that
    /// none of them takes is looked at on the disk. Names, not copies: another name of the same
    /// file may be gone or be another file by now. `Err` holds the words to show.
    pub fn copy_stays(&self, index: &Index, items: &[NodeId], item: NodeId) -> Result<(), String> {
        let chosen: HashSet<NodeId> = items.iter().copied().collect();
        let going = index.path(item).and_then(|path| literal(&path).ok()?.canonicalize().ok());
        for set in &self.sets {
            let (mut takes, mut stay) = (false, Vec::new());
            for (copy, &name) in set.copies.iter().flat_map(|copy| copy.names.iter().map(move |name| (copy, name))) {
                match Self::takers(index, &chosen, name) {
                    Some(takers) => takes |= takers.contains(&item),
                    None => stay.push((copy.modified, name)),
                }
            }
            let there = |&(modified, name): &(u64, NodeId)| {
                let Some(path) = index.path(name).and_then(|path| literal(&path).ok()) else { return false };
                let same = symlink_metadata(&path)
                    .is_ok_and(|data| is_on_disk(&data) && data.file_size() == set.size && data.last_write_time() == modified);
                // Where it really is: a link on the way may lead into what is about to go.
                same && path.canonicalize().is_ok_and(|path| going.as_ref().is_none_or(|going| !path.starts_with(going)))
            };
            if takes && !stay.iter().any(there) {
                let path = stay.first().and_then(|&(_, name)| index.path(name)).unwrap_or_default();
                return Err(format!(
                    "The copy that would stay, {}, is not there any more or has changed since it was compared. Scan again.",
                    path.display()
                ));
            }
        }
        Ok(())
    }
}
