mod common;
use common::*;
use memoger_core::index::Totals;
use memoger_core::scan::{ScanError, ScanOptions, scan, scan_with};
use memoger_core::winfs::read_dir_raw;
use memoger_core::zone::Classifier;
use std::io;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

fn none() -> Classifier {
    Classifier::new(vec![])
}

fn quiet() -> impl FnMut(&Totals, &Path) {
    |_, _| {}
}

fn running() -> AtomicBool {
    AtomicBool::new(false)
}

#[test]
fn scans_tree_and_totals_match() {
    let t = tmp();
    write(&t.path().join("a.bin"), 65_536);
    write(&t.path().join("d1/b.bin"), 65_536);
    write(&t.path().join("d1/d2/c.bin"), 65_536);
    let i = scan(t.path(), none(), &[], &ScanOptions::default(), &running(), &mut quiet()).unwrap();
    assert_eq!(i.totals().files, 3);
    assert_eq!(i.totals().dirs, 2);
    assert!(i.totals().disk_bytes >= 196_608);
    assert_eq!(i.totals().disk_bytes, i.info(i.root()).unwrap().disk_size);
}

#[test]
fn does_not_follow_junctions() {
    let t = tmp();
    write(&t.path().join("real/a.bin"), 65_536);
    junction(&t.path().join("alias"), &t.path().join("real"));
    let i = scan(t.path(), none(), &[], &ScanOptions::default(), &running(), &mut quiet()).unwrap();
    assert_eq!(i.totals().files, 1);
}

#[test]
fn hard_links_on_disk_are_counted_once() {
    let t = tmp();
    write(&t.path().join("store/f.bin"), 65_536);
    std::fs::create_dir(t.path().join("project")).unwrap();
    std::fs::hard_link(t.path().join("store/f.bin"), t.path().join("project/f.bin")).unwrap();
    let stores = [t.path().join("store")];
    let i = scan(t.path(), none(), &stores, &ScanOptions::default(), &running(), &mut quiet()).unwrap();
    let size_of = |name: &str| {
        let folder = *i.children(i.root()).iter().find(|c| i.info(**c).unwrap().name == name).unwrap();
        i.info(folder).unwrap().disk_size
    };
    assert_eq!(i.totals().files, 2);
    assert!(size_of("store") >= 65_536);
    assert_eq!(size_of("project"), 0);
    assert_eq!(i.totals().disk_bytes, size_of("store"));
}

#[test]
fn cancel_stops_the_scan() {
    let t = tmp();
    write(&t.path().join("a.bin"), 1);
    let r = scan(t.path(), none(), &[], &ScanOptions::default(), &AtomicBool::new(true), &mut quiet());
    assert!(matches!(r, Err(ScanError::Cancelled)));
}

#[test]
fn missing_directory_is_recorded_not_fatal() {
    let t = tmp();
    write(&t.path().join("ok/a.bin"), 65_536);
    std::fs::create_dir(t.path().join("gone")).unwrap();
    let gone = t.path().join("gone");
    let reader = |p: &Path| if p == gone { Err(io::ErrorKind::NotFound.into()) } else { read_dir_raw(p) };
    let i = scan_with(&reader, t.path(), none(), &[], &ScanOptions::default(), &running(), &mut quiet()).unwrap();
    assert_eq!(i.totals().files, 1);
    assert_eq!(i.unreadable(), vec![gone.clone()]);
}

#[test]
fn unreadable_root_is_an_error() {
    let r = scan(&tmp().path().join("nope"), none(), &[], &ScanOptions::default(), &running(), &mut quiet());
    assert!(matches!(r, Err(ScanError::RootUnreadable(_))));
}

#[test]
fn scans_deep_tree_past_max_path() {
    let t = tmp();
    let mut deep = t.path().to_path_buf();
    for _ in 0..10 {
        deep.push("a".repeat(40));
    }
    write(&deep.join("x.bin"), 65_536);
    assert!(deep.as_os_str().len() > 260);
    let i = scan(t.path(), none(), &[], &ScanOptions::default(), &running(), &mut quiet()).unwrap();
    assert_eq!(i.totals().files, 1);
    assert_eq!(i.totals().dirs, 10);
}

#[test]
fn progress_is_reported() {
    let t = tmp();
    write(&t.path().join("a.bin"), 1);
    write(&t.path().join("d1/b.bin"), 1);
    write(&t.path().join("d1/d2/c.bin"), 1);
    let opts = ScanOptions { progress_every: Duration::ZERO, ..ScanOptions::default() };
    let (mut calls, mut last_files) = (0, 0);
    let mut on_progress = |totals: &Totals, _: &Path| {
        calls += 1;
        last_files = totals.files;
    };
    scan(t.path(), none(), &[], &opts, &running(), &mut on_progress).unwrap();
    assert!(calls >= 2);
    assert_eq!(last_files, 3);
}

#[test]
fn a_relative_root_is_scanned_from_the_current_folder() {
    let i = scan(Path::new("src"), none(), &[], &ScanOptions::default(), &running(), &mut quiet()).unwrap();
    assert!(i.path(i.root()).unwrap().is_absolute());
    assert!(i.totals().files > 0);
}

#[test]
fn a_valid_cache_tag_is_read_and_a_wrong_one_is_not() {
    use memoger_core::rules::{RuleId, Verdict};
    let t = tmp();
    std::fs::create_dir_all(t.path().join("c1")).unwrap();
    std::fs::create_dir_all(t.path().join("c2")).unwrap();
    std::fs::write(t.path().join("c1/CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55\n# made by a test\n").unwrap();
    std::fs::write(t.path().join("c2/CACHEDIR.TAG"), "hello").unwrap();
    write(&t.path().join("c1/blob.bin"), 4_096);
    write(&t.path().join("c2/blob.bin"), 4_096);
    let i = scan(t.path(), none(), &[], &ScanOptions::default(), &running(), &mut quiet()).unwrap();
    let child = |name: &str| *i.children(i.root()).iter().find(|c| i.info(**c).unwrap().name == name).unwrap();
    assert_eq!(i.rule(child("c1")), Some(RuleId::CacheDirTag));
    assert_eq!(i.info(child("c1")).unwrap().verdict, Verdict::Safe);
    assert_eq!(i.rule(child("c2")), Some(RuleId::Default));
    assert_eq!(i.info(child("c2")).unwrap().verdict, Verdict::Review);
}

#[test]
fn a_hard_link_outside_a_scanned_folder_is_found_by_asking_windows() {
    use memoger_core::frees::frees_together;
    use memoger_core::winfs::link_count;
    let t = tmp();
    write(&t.path().join("a/f"), 8_192);
    write(&t.path().join("a/alone"), 4_096);
    std::fs::create_dir_all(t.path().join("b")).unwrap();
    std::fs::hard_link(t.path().join("a/f"), t.path().join("b/f")).unwrap();
    // Only `a` is scanned, so the scan sees one name of `f`.
    let i = scan(&t.path().join("a"), none(), &[], &ScanOptions::default(), &running(), &mut quiet()).unwrap();
    let size = |name: &str| {
        let id = *i.children(i.root()).iter().find(|c| i.info(**c).unwrap().name == name).unwrap();
        i.info(id).unwrap().disk_size
    };
    assert!(size("f") >= 8_192 && size("alone") >= 4_096);
    assert_eq!(frees_together(&i, &[i.root()], None), size("f") + size("alone"));
    assert_eq!(frees_together(&i, &[i.root()], Some(&|path| link_count(path).ok())), size("alone"));
}
