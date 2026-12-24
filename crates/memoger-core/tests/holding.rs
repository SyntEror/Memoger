//! The holding area on a real drive, always inside a temporary folder of the test's own.

mod common;
use common::*;
use memoger_core::holding::{HoldError, Holding, NewItem, Settled, SettledAs};
use memoger_core::rules::Verdict;
use memoger_core::winfs::read_dir_raw;
use std::ffi::OsString;
use std::io::Write;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

struct Bench {
    /// Deleted when the test ends.
    _tmp: tempfile::TempDir,
    work: PathBuf,
    h: Holding,
}

fn bench() -> Bench {
    let tmp = tmp();
    let work = tmp.path().join("work");
    std::fs::create_dir(&work).unwrap();
    let h = Holding::at(tmp.path().join("Held"));
    Bench { work, h, _tmp: tmp }
}

fn new(path: &Path) -> NewItem<'_> {
    NewItem { from: path, is_dir: path.is_dir(), size: 10, frees: 5, verdict: Verdict::Safe, reason: "test" }
}

/// `work\nm`, holding everything that could go wrong: a path past 260 characters, a read-only
/// file, a junction to `work\elsewhere`, and a file hard-linked to `work\store\f`.
fn awkward(work: &Path) -> PathBuf {
    let nm = work.join("nm");
    write(&deep(&nm).join("deep.txt"), 20);
    write(&nm.join("readonly.txt"), 30);
    let mut permissions = std::fs::metadata(nm.join("readonly.txt")).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(nm.join("readonly.txt"), permissions).unwrap();
    write(&work.join("elsewhere/keep.txt"), 40);
    junction(&nm.join("j"), &work.join("elsewhere"));
    write(&work.join("store/f"), 50);
    std::fs::hard_link(work.join("store/f"), nm.join("f")).unwrap();
    nm
}

fn held_ids(h: &Holding) -> Vec<u64> {
    h.open(9_000).unwrap().0.iter().map(|item| item.id).collect()
}

/// Nothing is left in `items`, not even an empty numbered folder.
fn items_is_empty(h: &Holding) -> bool {
    read_dir_raw(&h.folder().join("items")).unwrap().is_empty()
}

/// Files in the holding area that its journal no longer explains are named, never passed over.
#[test]
fn what_the_journal_has_lost_track_of_is_named() {
    let b = bench();
    for name in ["a", "b", "c"] {
        write(&b.work.join(name).join("f.txt"), 10);
        b.h.hold(new(&b.work.join(name)), 1).unwrap();
    }
    assert_eq!(b.h.strays().unwrap(), Vec::<PathBuf>::new());

    // One line damaged: that item is a stray, the others are still held.
    let text = std::fs::read_to_string(b.h.journal_path()).unwrap();
    std::fs::write(b.h.journal_path(), text.replacen("intent", "int\u{1}nt", 1)).unwrap();
    assert_eq!(held_ids(&b.h), [2, 3]);
    assert_eq!(b.h.strays().unwrap(), [b.h.item_path(1).join("a")]);

    // No journal at all: every one of them, and the files are untouched.
    std::fs::remove_file(b.h.journal_path()).unwrap();
    assert_eq!(held_ids(&b.h), Vec::<u64>::new());
    assert_eq!(b.h.strays().unwrap(), [("a", 1), ("b", 2), ("c", 3)].map(|(name, id)| b.h.item_path(id).join(name)));
    assert!(b.h.item_path(1).join("a").join("f.txt").exists());
}

#[test]
fn nothing_is_a_stray_when_there_is_no_holding_area() {
    assert_eq!(bench().h.strays().unwrap(), Vec::<PathBuf>::new());
}

fn append(h: &Holding, text: &str) {
    let mut journal = std::fs::OpenOptions::new().append(true).open(h.journal_path()).unwrap();
    journal.write_all(text.as_bytes()).unwrap();
}

fn intent(id: u64, from: &str) -> String {
    let line = serde_json::json!({
        "op": "intent", "id": id, "from": from, "isDir": true, "at": 1, "size": 1, "frees": 1, "verdict": "safe", "reason": "test",
    });
    format!("{line}\n")
}

fn settled(id: u64, name: &str, what: SettledAs) -> Vec<Settled> {
    vec![Settled { id, name: name.into(), what }]
}

/// Holds something and puts it back, so the holding folder and its journal exist.
fn made(b: &Bench) {
    write(&b.work.join("first"), 1);
    let held = b.h.hold(new(&b.work.join("first")), 1).unwrap();
    b.h.restore(held.id, 2).unwrap();
}

#[test]
fn a_round_trip_puts_everything_back_exactly() {
    let b = bench();
    let nm = awkward(&b.work);
    let before = snapshot(&nm);
    assert!(before.len() > 12);
    let held = b.h.hold(new(&nm), 1_000).unwrap();
    assert!(!nm.exists());
    assert_eq!(snapshot(&b.h.item_path(held.id).join("nm")), before);
    let (items, settled) = b.h.open(2_000).unwrap();
    assert_eq!(items, vec![held.clone()]);
    assert!(settled.is_empty());
    assert_eq!(
        (held.from.as_str(), held.name.as_str(), held.verdict, held.reason.as_str(), held.removed_ms),
        (nm.to_str().unwrap(), "nm", Verdict::Safe, "test", 1_000)
    );
    assert_eq!((held.is_dir, held.size, held.frees), (true, 10, 5));

    assert_eq!(b.h.restore(held.id, 3_000).unwrap(), nm);
    assert_eq!(snapshot(&nm), before);
    assert!(b.h.open(4_000).unwrap().0.is_empty());
    assert!(!b.h.item_path(held.id).exists());
    assert!(b.work.join("elsewhere/keep.txt").exists(), "the junction's target was never touched");
    // The hard link is still one file with two names, not a copy.
    assert_eq!(memoger_core::winfs::link_count(&nm.join("f")).unwrap(), 2);
}

#[test]
fn the_folder_explains_itself() {
    let b = bench();
    made(&b);
    assert_eq!(
        std::fs::read_to_string(b.h.folder().join("README.txt")).unwrap().trim_end(),
        "This folder belongs to Memoger. It holds things you removed with Memoger so that they can be put back. \
         Do not rename, move or edit anything in here. To put something back, or to delete these for good, open \
         Memoger and choose Holding area."
    );
    assert_eq!(Holding::for_drive('c').folder(), Path::new(r"C:\Memoger Holding"));
}

#[test]
fn a_name_that_is_not_valid_unicode_goes_back_exactly() {
    let b = bench();
    let name = OsString::from_wide(&[0xD800, 0x61]);
    let path = b.work.join(&name);
    std::fs::write(&path, "x").unwrap();
    let held = b.h.hold(new(&path), 1).unwrap();
    assert!(!path.exists());
    assert_eq!(b.h.open(2).unwrap().0.len(), 1);
    assert_eq!(b.h.restore(held.id, 3).unwrap(), path);
    let names: Vec<OsString> = read_dir_raw(&b.work).unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(names, vec![name]);
}

#[test]
fn a_name_ending_in_a_dot_goes_back_exactly() {
    // Windows' usual path rules drop the dot, and would then name another file.
    let b = bench();
    let verbatim = |name: &str| PathBuf::from(format!(r"\\?\{}\{name}", b.work.display()));
    std::fs::write(verbatim("x."), "dotted").unwrap();
    std::fs::write(b.work.join("x"), "plain").unwrap();
    let held = b.h.hold(NewItem { is_dir: false, ..new(&b.work.join("x.")) }, 1).unwrap();
    assert_eq!(std::fs::read(b.work.join("x")).unwrap(), b"plain");
    b.h.restore(held.id, 2).unwrap();
    assert_eq!(std::fs::read(verbatim("x.")).unwrap(), b"dotted");
}

#[test]
fn restore_never_overwrites() {
    let b = bench();
    let nm = awkward(&b.work);
    let before = snapshot(&nm);
    let held = b.h.hold(new(&nm), 1).unwrap();
    write(&nm.join("reinstalled.txt"), 3);
    let recreated = snapshot(&nm);
    assert!(matches!(b.h.restore(held.id, 2), Err(HoldError::Exists)));
    assert_eq!(snapshot(&nm), recreated);
    assert_eq!(snapshot(&b.h.item_path(held.id).join("nm")), before);
    assert_eq!(held_ids(&b.h), [held.id]);
}

#[test]
fn restore_recreates_missing_folders_above() {
    let b = bench();
    write(&b.work.join("a/b/nm/f"), 5);
    let nm = b.work.join("a/b/nm").components().collect::<PathBuf>();
    let before = snapshot(&nm);
    let held = b.h.hold(new(&nm), 1).unwrap();
    std::fs::remove_dir_all(&b.work).unwrap();
    assert_eq!(b.h.restore(held.id, 2).unwrap(), nm);
    assert_eq!(snapshot(&nm), before);
}

#[test]
fn a_file_in_use_stays_where_it_is() {
    let b = bench();
    let path = b.work.join("open.bin");
    write(&path, 100);
    let open = lock(&path);
    assert!(matches!(b.h.hold(new(&path), 1), Err(HoldError::InUse(_))));
    drop(open);
    assert_eq!(std::fs::read(&path).unwrap().len(), 100);
    assert!(held_ids(&b.h).is_empty());
    assert!(items_is_empty(&b.h));
}

#[test]
fn a_folder_with_a_file_in_use_is_not_half_moved() {
    let b = bench();
    let nm = awkward(&b.work);
    write(&nm.join("open.bin"), 100);
    let before = snapshot(&nm);
    let open = lock(&nm.join("open.bin"));
    assert!(matches!(b.h.hold(new(&nm), 1), Err(HoldError::InUse(_))));
    drop(open);
    assert_eq!(snapshot(&nm), before);
    assert!(items_is_empty(&b.h));
    assert!(b.h.open(2).unwrap().1.is_empty(), "nothing to settle: the refusal was recorded");
}

#[test]
fn what_is_not_there_or_is_a_link_is_not_held() {
    let b = bench();
    assert!(matches!(b.h.hold(NewItem { is_dir: true, ..new(&b.work.join("missing")) }, 1), Err(HoldError::Gone)));
    write(&b.work.join("elsewhere/keep.txt"), 1);
    junction(&b.work.join("j"), &b.work.join("elsewhere"));
    assert!(matches!(b.h.hold(new(&b.work.join("j")), 1), Err(HoldError::Io(_))));
    // Nor a link where the scan saw a file.
    assert!(matches!(b.h.hold(NewItem { is_dir: false, ..new(&b.work.join("j")) }, 1), Err(HoldError::Io(_))));
    assert!(b.work.join("j").exists() && b.work.join("elsewhere/keep.txt").exists());
    // A folder where the scan saw a file.
    assert!(matches!(b.h.hold(NewItem { is_dir: false, ..new(&b.work.join("elsewhere")) }, 1), Err(HoldError::Io(_))));
    assert!(b.work.join("elsewhere/keep.txt").exists());
}

#[test]
fn emptying_deletes_only_that_item() {
    let b = bench();
    let nm = awkward(&b.work);
    let first = b.h.hold(new(&nm), 1).unwrap();
    write(&b.work.join("other/f"), 5);
    let second = b.h.hold(new(&b.work.join("other")), 2).unwrap();
    b.h.empty(first.id, 3).unwrap();
    assert!(!b.h.item_path(first.id).exists());
    assert!(b.work.join("elsewhere/keep.txt").exists(), "the junction's target was never touched");
    assert_eq!(std::fs::read(b.work.join("store/f")).unwrap().len(), 50, "the hard link's other name is intact");
    assert_eq!(held_ids(&b.h), [second.id]);
    assert!(b.h.item_path(second.id).join("other/f").exists());
    assert!(matches!(b.h.restore(first.id, 4), Err(HoldError::UnknownId)));
    assert!(matches!(b.h.empty(first.id, 4), Err(HoldError::UnknownId)));
    assert!(matches!(b.h.empty(99, 4), Err(HoldError::UnknownId)));
}

#[test]
fn an_item_that_could_not_be_deleted_whole_is_finished_later() {
    let b = bench();
    write(&b.work.join("nm/a"), 5);
    write(&b.work.join("nm/open.bin"), 5);
    let held = b.h.hold(new(&b.work.join("nm")), 1).unwrap();
    let open = lock(&b.h.item_path(held.id).join("nm/open.bin"));
    assert!(matches!(b.h.empty(held.id, 2), Err(HoldError::InUse(_))));
    // Part of it may be gone: it is not offered for putting back.
    assert!(held_ids(&b.h).is_empty());
    assert!(matches!(b.h.restore(held.id, 3), Err(HoldError::UnknownId)));
    drop(open);
    assert_eq!(b.h.open(4).unwrap(), (vec![], settled(held.id, "nm", SettledAs::FinishedDeleting)));
    assert!(!b.h.item_path(held.id).exists());
}

#[test]
fn two_items_with_the_same_name_do_not_clash() {
    let b = bench();
    let nm = b.work.join("nm");
    write(&nm.join("first"), 1);
    let first = b.h.hold(new(&nm), 1).unwrap();
    write(&nm.join("second"), 1);
    let second = b.h.hold(new(&nm), 2).unwrap();
    assert_ne!(first.id, second.id);
    assert_eq!(held_ids(&b.h), [first.id, second.id]);
    b.h.restore(second.id, 3).unwrap();
    assert!(nm.join("second").exists());
    assert!(matches!(b.h.restore(first.id, 4), Err(HoldError::Exists)));
    std::fs::remove_dir_all(&nm).unwrap();
    b.h.restore(first.id, 5).unwrap();
    assert!(nm.join("first").exists());
}

#[test]
fn an_id_is_never_used_twice() {
    // Not even after the item it belonged to is gone: the journal still tells its story.
    let b = bench();
    made(&b);
    write(&b.work.join("nm/f"), 1);
    let held = b.h.hold(new(&b.work.join("nm")), 3).unwrap();
    assert_eq!(held.id, 2);
    // A numbered folder the journal does not know is left alone.
    std::fs::create_dir(b.h.item_path(3)).unwrap();
    std::fs::write(b.h.item_path(3).join("x"), "someone's").unwrap();
    write(&b.work.join("more"), 1);
    assert_eq!(b.h.hold(new(&b.work.join("more")), 4).unwrap().id, 4);
    assert_eq!(std::fs::read(b.h.item_path(3).join("x")).unwrap(), b"someone's");
}

#[test]
fn interrupted_before_the_move_is_settled() {
    let b = bench();
    made(&b);
    write(&b.work.join("nm/f"), 1);
    std::fs::create_dir(b.h.item_path(7)).unwrap();
    append(&b.h, &intent(7, b.work.join("nm").to_str().unwrap()));
    assert_eq!(b.h.open(5).unwrap(), (vec![], settled(7, "nm", SettledAs::NeverMoved)));
    assert!(b.work.join("nm/f").exists());
    assert!(items_is_empty(&b.h));
    assert_eq!(b.h.open(6).unwrap(), (vec![], vec![]), "settled once");
}

#[test]
fn interrupted_after_the_move_is_settled() {
    let b = bench();
    made(&b);
    write(&b.work.join("nm/f"), 1);
    append(&b.h, &intent(7, b.work.join("nm").to_str().unwrap()));
    std::fs::create_dir(b.h.item_path(7)).unwrap();
    std::fs::rename(b.work.join("nm"), b.h.item_path(7).join("nm")).unwrap();
    let (items, what) = b.h.open(5).unwrap();
    assert_eq!((items.len(), items[0].id, items[0].name.as_str()), (1, 7, "nm"));
    assert_eq!(what, settled(7, "nm", SettledAs::WasMoved));
    b.h.restore(7, 6).unwrap();
    assert!(b.work.join("nm/f").exists());
}

#[test]
fn interrupted_with_the_item_nowhere_is_reported() {
    let b = bench();
    made(&b);
    append(&b.h, &intent(7, b.work.join("nm").to_str().unwrap()));
    assert_eq!(b.h.open(5).unwrap(), (vec![], settled(7, "nm", SettledAs::Missing)));
}

#[test]
fn interrupted_after_putting_back_is_not_called_missing() {
    // The move back happened, the record of it did not.
    let b = bench();
    let nm = b.work.join("nm");
    write(&nm.join("f"), 1);
    let held = b.h.hold(new(&nm), 1).unwrap();
    std::fs::rename(b.h.item_path(held.id).join("nm"), &nm).unwrap();
    assert_eq!(b.h.open(2).unwrap(), (vec![], vec![]));
    assert!(nm.join("f").exists());
    assert!(items_is_empty(&b.h));
}

#[test]
fn interrupted_while_emptying_finishes_the_job() {
    let b = bench();
    write(&b.work.join("nm/f"), 1);
    let held = b.h.hold(new(&b.work.join("nm")), 1).unwrap();
    append(&b.h, &format!("{{\"op\":\"emptying\",\"id\":{},\"at\":2}}\n", held.id));
    assert_eq!(b.h.open(3).unwrap(), (vec![], settled(held.id, "nm", SettledAs::FinishedDeleting)));
    assert!(!b.h.item_path(held.id).exists());
}

#[test]
fn an_item_deleted_behind_memogers_back_is_reported() {
    let b = bench();
    write(&b.work.join("nm/f"), 1);
    let held = b.h.hold(new(&b.work.join("nm")), 1).unwrap();
    std::fs::remove_dir_all(b.h.item_path(held.id)).unwrap();
    assert_eq!(b.h.open(2).unwrap(), (vec![], settled(held.id, "nm", SettledAs::Missing)));
    assert_eq!(b.h.open(3).unwrap(), (vec![], vec![]));
}

#[test]
fn a_holding_folder_that_is_a_link_is_refused() {
    let b = bench();
    write(&b.work.join("nm/f"), 1);
    write(&b.work.join("elsewhere/keep.txt"), 1);
    junction(b.h.folder(), &b.work.join("elsewhere"));
    let before = snapshot(&b.work);
    assert!(matches!(b.h.hold(new(&b.work.join("nm")), 1), Err(HoldError::NotOurs)));
    assert!(matches!(b.h.open(1), Err(HoldError::NotOurs)));
    assert!(matches!(b.h.empty(1, 1), Err(HoldError::NotOurs)));
    assert!(matches!(b.h.restore(1, 1), Err(HoldError::NotOurs)));
    assert_eq!(snapshot(&b.work), before);
}

#[test]
fn a_link_in_place_of_the_items_folder_is_refused() {
    // `items\1` would then be a folder somewhere else, and emptying it would delete that.
    let b = bench();
    write(&b.work.join("nm/f"), 1);
    let held = b.h.hold(new(&b.work.join("nm")), 1).unwrap();
    let items = b.h.folder().join("items");
    std::fs::rename(&items, b.h.folder().join("moved")).unwrap();
    write(&b.work.join(format!("elsewhere/{}/nm/keep.txt", held.id)), 1);
    junction(&items, &b.work.join("elsewhere"));
    assert!(matches!(b.h.empty(held.id, 2), Err(HoldError::NotOurs)));
    assert!(matches!(b.h.open(2), Err(HoldError::NotOurs)));
    assert!(b.work.join(format!("elsewhere/{}/nm/keep.txt", held.id)).exists());
}

#[test]
fn a_file_where_the_holding_folder_should_be_is_refused() {
    let b = bench();
    write(&b.work.join("nm/f"), 1);
    std::fs::write(b.h.folder(), "not a folder").unwrap();
    assert!(matches!(b.h.hold(new(&b.work.join("nm")), 1), Err(HoldError::NotOurs)));
    assert!(b.work.join("nm/f").exists());
    assert_eq!(std::fs::read(b.h.folder()).unwrap(), b"not a folder");
}

#[test]
fn a_torn_last_line_is_ignored() {
    let b = bench();
    write(&b.work.join("nm/f"), 1);
    let held = b.h.hold(new(&b.work.join("nm")), 1).unwrap();
    append(&b.h, "{\"op\":\"emptying\",\"id\":");
    assert_eq!(held_ids(&b.h), [held.id]);
    // The next record starts on a line of its own instead of being glued to the torn one.
    write(&b.work.join("more"), 1);
    let more = b.h.hold(new(&b.work.join("more")), 2).unwrap();
    assert_eq!(held_ids(&b.h), [held.id, more.id]);
    b.h.restore(held.id, 3).unwrap();
    assert_eq!(held_ids(&b.h), [more.id]);
}

#[test]
fn nothing_is_created_until_something_is_held() {
    let b = bench();
    assert_eq!(b.h.open(1).unwrap(), (vec![], vec![]));
    assert!(matches!(b.h.empty(1, 1), Err(HoldError::UnknownId)));
    assert!(matches!(b.h.restore(1, 1), Err(HoldError::UnknownId)));
    assert!(!b.h.folder().exists());
}

#[test]
fn a_journal_that_points_off_the_drive_is_refused() {
    let b = bench();
    made(&b);
    let up = format!(r"{}\nm\..\..\x", b.work.display());
    for (id, from) in [(5, r"\\server\share\x"), (6, up.as_str()), (7, r"work\x"), (8, r"Q:\x"), (9, r"C:x")] {
        write(&b.h.item_path(id).join("x"), 3);
        append(&b.h, &intent(id, from));
        append(&b.h, &format!("{{\"op\":\"moved\",\"id\":{id},\"at\":1}}\n"));
        // Memoger's own refusal, before Windows is asked.
        assert!(matches!(b.h.restore(id, 2), Err(HoldError::Io(e)) if e.to_string().starts_with("The journal names")), "{from}");
        assert!(b.h.item_path(id).join("x").exists(), "{from}");
    }
}
