//! Finding identical files, and never taking the last copy. Real files, always inside a
//! temporary folder of the test's own.

mod common;
use common::*;
use memoger_core::duplicates::{Candidate, Duplicates, Progress, candidates, find, find_with};
use memoger_core::holding::Holding;
use memoger_core::index::{Index, NodeId};
use memoger_core::remove::{Outcome, remove};
use memoger_core::scan::{ScanOptions, scan};
use memoger_core::winfs::open_quietly;
use memoger_core::zone::Classifier;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

const KB: usize = 1024;

/// Writes `len` bytes that differ from place to place, with one byte changed at `odd`.
fn put(path: &Path, len: usize, odd: Option<usize>) {
    let mut bytes: Vec<u8> = (0..len).map(|n| (n * 31 % 251) as u8).collect();
    if let Some(at) = odd {
        bytes[at] ^= 0xFF;
    }
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

struct Bench {
    tmp: tempfile::TempDir,
}

impl Bench {
    /// Files of 300 KB with the same contents, below `work`.
    fn with(copies: &[&str]) -> Bench {
        let bench = Bench { tmp: tmp() };
        fs::create_dir(bench.tmp.path().join("work")).unwrap();
        copies.iter().for_each(|name| put(&bench.at(name), 300 * KB, None));
        bench
    }

    fn at(&self, below: &str) -> PathBuf {
        self.tmp.path().join("work").join(below).components().collect()
    }

    fn scan(&self) -> Index {
        let root = self.tmp.path().join("work");
        scan(&root, Classifier::new(vec![]), &[], &ScanOptions::default(), &AtomicBool::new(false), &mut |_, _| {}).unwrap()
    }

    fn id(&self, index: &Index, below: &str) -> NodeId {
        (0..index.len() as u32).map(NodeId).find(|&id| index.path(id).as_ref() == Some(&self.at(below))).unwrap()
    }

    fn found(&self, index: &Index) -> Duplicates {
        find(candidates(index, 1), &AtomicBool::new(false), &|_| {}).unwrap()
    }

    /// The copies of each set, by path below `work`.
    fn sets(&self, index: &Index, found: &Duplicates) -> Vec<Vec<String>> {
        let name = |id: NodeId| index.path(id).unwrap().strip_prefix(self.at("")).unwrap().to_string_lossy().into_owned();
        found.sets.iter().map(|set| set.copies.iter().map(|copy| name(copy.names[0])).collect()).collect()
    }

    fn remove(&self, index: &mut Index, known: &Duplicates, below: &[&str]) -> Vec<Outcome> {
        let items: Vec<NodeId> = below.iter().map(|path| self.id(index, path)).collect();
        let holding = |_: &Path| Holding::at(self.tmp.path().join("Held"));
        let now = ScanOptions::default().now_ms;
        let done = remove(index, &items, &Classifier::new(vec![]), &holding, now, Some(known), &mut |_, _| {});
        done.into_iter().map(|(_, outcome)| outcome).collect()
    }
}

fn is_refused(outcome: &Outcome, part: &str) -> bool {
    matches!(outcome, Outcome::Refused { why } if why.contains(part))
}

fn moved(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Moved { .. })
}

const LAST: &str = "every copy";

#[test]
fn files_with_the_same_contents_are_a_set() {
    let b = Bench::with(&["a.bin", "sub/b.bin", "sub/c.bin"]);
    put(&b.at("other.bin"), 200 * KB, None);
    let i = b.scan();
    let found = b.found(&i);
    assert_eq!(b.sets(&i, &found), [["a.bin", r"sub\b.bin", r"sub\c.bin"]]);
    let disk = i.info(b.id(&i, "a.bin")).unwrap().disk_size;
    assert_eq!((found.sets[0].size, found.sets[0].frees(&i)), (300 * KB as u64, 2 * disk));
    assert_eq!(found.unread, 0);
}

#[test]
fn one_different_byte_anywhere_is_not_a_set() {
    for odd in [0, 150 * KB, 300 * KB - 1] {
        let b = Bench::with(&["a.bin"]);
        put(&b.at("b.bin"), 300 * KB, Some(odd));
        let i = b.scan();
        assert!(b.found(&i).sets.is_empty(), "byte {odd}");
    }
}

#[test]
fn hard_links_to_one_file_are_not_duplicates() {
    let b = Bench::with(&["a.bin"]);
    fs::hard_link(b.at("a.bin"), b.at("again.bin")).unwrap();
    let i = b.scan();
    assert!(candidates(&i, 1).is_empty(), "nothing of the same size to compare");
    // With a real copy beside it, the linked file is one copy with two names.
    put(&b.at("copy.bin"), 300 * KB, None);
    let i = b.scan();
    let found = b.found(&i);
    assert_eq!(found.sets.len(), 1);
    let mut names: Vec<usize> = found.sets[0].copies.iter().map(|copy| copy.names.len()).collect();
    names.sort();
    assert_eq!(names, [1, 2]);
}

#[test]
fn small_files_and_safe_folders_are_left_out() {
    let b = Bench::with(&["a.bin", "b.bin"]);
    write(&b.at("app/package.json"), 2);
    write(&b.at("app/pnpm-lock.yaml"), 3);
    put(&b.at("app/node_modules/x.bin"), 300 * KB, None);
    let i = b.scan();
    let names = candidates(&i, 300 * KB as u64);
    assert_eq!(names.len(), 2);
    assert!(candidates(&i, 300 * KB as u64 + 1).is_empty());
}

/// Every path the search opens.
fn opened(list: Vec<Candidate>) -> (Vec<PathBuf>, Duplicates) {
    let seen = Mutex::new(Vec::new());
    let open = |path: &Path| {
        seen.lock().unwrap().push(path.to_path_buf());
        open_quietly(path)
    };
    let found = find_with(&open, list, &AtomicBool::new(false), &|_| {}).unwrap();
    (seen.into_inner().unwrap(), found)
}

#[test]
fn a_file_that_is_only_in_the_cloud_is_never_opened() {
    let b = Bench::with(&["a.bin", "b.bin", "cloud.bin"]);
    // It was on the disk when the scan saw it, and is not any more.
    let list = candidates(&b.scan(), 1);
    assert_eq!(list.len(), 3);
    let done = std::process::Command::new("attrib").arg("+O").arg(b.at("cloud.bin")).status().unwrap();
    assert!(done.success());
    let (seen, found) = opened(list);
    assert!(seen.contains(&b.at("a.bin")) && !seen.contains(&b.at("cloud.bin")), "{seen:?}");
    assert_eq!((found.sets[0].copies.len(), found.unread), (2, 1));
}

#[test]
fn a_file_replaced_by_a_link_is_never_opened() {
    let b = Bench::with(&["in/a.bin", "b.bin", "c.bin"]);
    let list = candidates(&b.scan(), 1);
    fs::rename(b.at("in/a.bin"), b.at("moved.bin")).unwrap();
    fs::remove_dir(b.at("in")).unwrap();
    junction(&b.at("in"), &b.at(""));
    let (seen, _) = opened(list);
    assert!(!seen.contains(&b.at("in/a.bin")));
}

#[test]
fn a_file_that_changes_is_dropped() {
    // Since the scan.
    let b = Bench::with(&["a.bin", "b.bin"]);
    let i = b.scan();
    let list = candidates(&i, 1);
    let file = fs::File::options().write(true).open(b.at("b.bin")).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(900)).unwrap();
    drop(file);
    let (_, found) = opened(list);
    assert_eq!((found.sets.len(), found.unread), (0, 1));

    // While it is read: another program saves it after the search opened it.
    let b = Bench::with(&["a.bin", "b.bin"]);
    let i = b.scan();
    let target = b.at("b.bin");
    let open = |path: &Path| {
        let answer = open_quietly(path);
        if path == target {
            let file = fs::File::options().write(true).open(path).unwrap();
            file.set_modified(SystemTime::now() + Duration::from_secs(900)).unwrap();
        }
        answer
    };
    let found = find_with(&open, candidates(&i, 1), &AtomicBool::new(false), &|_| {}).unwrap();
    assert!(found.sets.is_empty());
}

#[test]
fn a_file_in_use_is_passed_over() {
    let b = Bench::with(&["a.bin", "b.bin", "c.bin"]);
    let i = b.scan();
    let _busy = lock(&b.at("a.bin"));
    let found = b.found(&i);
    assert_eq!(b.sets(&i, &found), [["b.bin", "c.bin"]]);
    assert_eq!(found.unread, 1);
}

#[test]
fn cancelling_leaves_no_half_results() {
    let b = Bench::with(&["a.bin", "b.bin"]);
    let list = candidates(&b.scan(), 1);
    assert!(find(list.clone(), &AtomicBool::new(true), &|_| {}).is_none());
    // In the middle of the reading.
    let cancel = AtomicBool::new(false);
    let open = |path: &Path| {
        cancel.store(true, Ordering::Relaxed);
        open_quietly(path)
    };
    assert!(find_with(&open, list, &cancel, &|_| {}).is_none());
}

#[test]
fn progress_ends_at_everything_read() {
    let b = Bench::with(&["a.bin", "b.bin"]);
    let told: Mutex<Vec<Progress>> = Mutex::new(Vec::new());
    find(candidates(&b.scan(), 1), &AtomicBool::new(false), &|progress| told.lock().unwrap().push(progress)).unwrap();
    let last = told.into_inner().unwrap().pop().unwrap();
    assert_eq!((last.files, last.of_files), (2, 2));
    assert_eq!((last.bytes, last.of_bytes), (600 * KB as u64, 600 * KB as u64));
}

#[test]
fn reading_leaves_every_date_alone() {
    let b = Bench::with(&["a.bin", "b.bin"]);
    let long_ago = SystemTime::now() - Duration::from_secs(400 * 86_400);
    for name in ["a.bin", "b.bin"] {
        let file = fs::File::options().write(true).open(b.at(name)).unwrap();
        file.set_times(fs::FileTimes::new().set_accessed(long_ago).set_modified(long_ago)).unwrap();
    }
    let i = b.scan();
    let dates = |name: &str| {
        let data = fs::metadata(b.at(name)).unwrap();
        (data.accessed().unwrap(), data.modified().unwrap(), data.created().unwrap())
    };
    let before = [dates("a.bin"), dates("b.bin")];
    let found = b.found(&i);
    assert_eq!((found.sets.len(), found.dates_may_move), (1, 0));
    assert_eq!([dates("a.bin"), dates("b.bin")], before);
}

#[test]
fn a_file_whose_dates_may_not_be_touched_is_read_normally() {
    let b = Bench::with(&["a.bin", "b.bin"]);
    let user = std::env::var("USERNAME").unwrap();
    let path = b.at("a.bin");
    let done = std::process::Command::new("icacls").arg(&path).arg("/deny").arg(format!("{user}:(WA)")).output().unwrap();
    assert!(done.status.success());
    let (file, quiet) = open_quietly(&path).unwrap();
    assert_eq!(file.metadata().unwrap().len(), 300 * KB as u64);
    assert!(!quiet);
    assert_eq!(b.found(&b.scan()).dates_may_move, 1);
}

// The last copy.

#[test]
fn removing_all_copies_is_refused_and_removing_all_but_one_is_not() {
    let b = Bench::with(&["a.bin", "b.bin", "c.bin"]);
    let mut i = b.scan();
    let known = b.found(&i);
    let all = b.remove(&mut i, &known, &["a.bin", "b.bin", "c.bin"]);
    assert!(all.iter().all(|outcome| is_refused(outcome, LAST)), "{all:?}");
    assert!(["a.bin", "b.bin", "c.bin"].iter().all(|name| b.at(name).exists()));
    assert!(b.remove(&mut i, &known, &["a.bin", "b.bin"]).iter().all(moved));
    assert!(b.at("c.bin").exists());
}

#[test]
fn the_last_copy_is_protected_through_folders() {
    let b = Bench::with(&["one/deep/a.bin", "two/b.bin"]);
    write(&b.at("notes.txt"), 5);
    let mut i = b.scan();
    let known = b.found(&i);
    let done = b.remove(&mut i, &known, &["one", "two/b.bin", "notes.txt"]);
    // In scan order; what has nothing to do with the set still moves.
    let refused = done.iter().filter(|outcome| is_refused(outcome, LAST)).count();
    assert_eq!((refused, done.iter().filter(|outcome| moved(outcome)).count()), (2, 1), "{done:?}");
    let one = b.id(&i, "one");
    let blocked = known.blocked(&i, &[one, b.id(&i, "two")]);
    assert!(blocked[&one].contains("a.bin"), "it names the file: {}", blocked[&one]);
    assert!(known.blocked(&i, &[one]).is_empty());
}

#[test]
fn the_last_copy_is_protected_across_two_removals() {
    let b = Bench::with(&["a.bin", "b.bin"]);
    let mut i = b.scan();
    let known = b.found(&i);
    assert!(moved(&b.remove(&mut i, &known, &["a.bin"])[0]));
    assert!(is_refused(&b.remove(&mut i, &known, &["b.bin"])[0], LAST));
    // Put back, it is a copy again.
    Holding::at(b.tmp.path().join("Held")).restore(1, 0).unwrap();
    i.mark_back(b.id(&i, "a.bin"));
    assert!(moved(&b.remove(&mut i, &known, &["b.bin"])[0]));
}

#[test]
fn a_missing_or_changed_last_copy_blocks_the_others() {
    let harm: [(&str, fn(&Path)); 4] = [
        ("deleted", |path| fs::remove_file(path).unwrap()),
        ("shorter", |path| fs::write(path, "x").unwrap()),
        ("saved again", |path| {
            let file = fs::File::options().write(true).open(path).unwrap();
            file.set_modified(SystemTime::now() + Duration::from_secs(60)).unwrap();
        }),
        ("only in the cloud", |path| {
            assert!(std::process::Command::new("attrib").arg("+O").arg(path).status().unwrap().success())
        }),
    ];
    for (what, harm) in harm {
        let b = Bench::with(&["a.bin", "b.bin", "stays.bin"]);
        let mut i = b.scan();
        let known = b.found(&i);
        harm(&b.at("stays.bin"));
        let done = b.remove(&mut i, &known, &["a.bin", "b.bin"]);
        assert!(done.iter().all(|outcome| is_refused(outcome, "stays.bin")), "{what}: {done:?}");
        assert!(b.at("a.bin").exists() && b.at("b.bin").exists());
    }
}

#[test]
fn a_last_copy_reached_only_through_what_is_moved_does_not_count() {
    let b = Bench::with(&["one/a.bin", "two/a.bin"]);
    let saved = SystemTime::now() - Duration::from_secs(900);
    for name in ["one/a.bin", "two/a.bin"] {
        fs::File::options().write(true).open(b.at(name)).unwrap().set_modified(saved).unwrap();
    }
    let mut i = b.scan();
    let known = b.found(&i);
    // `two` turned into another name for `one`: its a.bin is the very file that would go.
    fs::remove_dir_all(b.at("two")).unwrap();
    junction(&b.at("two"), &b.at("one"));
    assert!(b.at("two/a.bin").exists());
    let done = b.remove(&mut i, &known, &["one"]);
    assert!(is_refused(&done[0], "The copy that would stay"), "{done:?}");
}

#[test]
fn one_name_of_a_linked_copy_is_not_the_copy() {
    let b = Bench::with(&["a.bin", "b.bin"]);
    fs::hard_link(b.at("a.bin"), b.at("again.bin")).unwrap();
    let mut i = b.scan();
    let known = b.found(&i);
    let ids = |names: &[&str]| -> Vec<NodeId> { names.iter().map(|name| b.id(&i, name)).collect() };
    assert!(known.blocked(&i, &ids(&["a.bin", "b.bin"])).is_empty(), "again.bin still holds the contents");
    assert_eq!(known.blocked(&i, &ids(&["a.bin", "again.bin", "b.bin"])).len(), 3);
    assert!(b.remove(&mut i, &known, &["a.bin", "b.bin"]).iter().all(moved));
}

/// Two copies, `a.bin` and `z.bin`; the second had another name when it was scanned.
fn linked() -> (Bench, Index, Duplicates) {
    let b = Bench::with(&["a.bin", "z.bin"]);
    fs::hard_link(b.at("z.bin"), b.at("again.bin")).unwrap();
    let i = b.scan();
    let known = b.found(&i);
    (b, i, known)
}

#[test]
fn a_name_that_is_gone_or_replaced_does_not_stand_for_the_copy() {
    for replaced in [false, true] {
        for order in [["a.bin", "z.bin"], ["z.bin", "a.bin"]] {
            let (b, mut i, known) = linked();
            fs::remove_file(b.at("again.bin")).unwrap();
            if replaced {
                put(&b.at("again.bin"), 300 * KB, Some(7));
            }
            b.remove(&mut i, &known, &order);
            assert!(b.at("a.bin").exists() || b.at("z.bin").exists(), "{order:?}, replaced: {replaced}");
        }
    }
}

#[test]
fn the_last_name_stays_when_the_copies_go_one_removal_at_a_time() {
    let (b, mut i, known) = linked();
    assert!(b.remove(&mut i, &known, &["a.bin"]).iter().all(moved));
    fs::remove_file(b.at("again.bin")).unwrap();
    assert!(!b.remove(&mut i, &known, &["z.bin"]).iter().any(moved));
    assert!(b.at("z.bin").exists());
}

#[test]
fn a_copy_moved_away_frees_nothing_more() {
    let b = Bench::with(&["a.bin", "b.bin", "c.bin"]);
    let mut i = b.scan();
    let known = b.found(&i);
    let before = known.sets[0].frees(&i);
    assert!(b.remove(&mut i, &known, &["a.bin"]).iter().all(moved));
    assert_eq!(known.sets[0].frees(&i), before / 2);
}
