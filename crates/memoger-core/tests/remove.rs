//! Removal on a real drive, always inside a temporary folder of the test's own.

mod common;
use common::*;
use memoger_core::category::Category;
use memoger_core::holding::{HeldItem, Holding};
use memoger_core::index::{Index, NodeId};
use memoger_core::remove::{Outcome, remove};
use memoger_core::rules::{RuleId, Verdict};
use memoger_core::scan::{ScanOptions, scan};
use memoger_core::zone::{Classifier, Zone};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

struct Bench {
    tmp: tempfile::TempDir,
    work: PathBuf,
}

/// `work\app`, a project with its proof, sources and installed packages.
fn proj() -> Bench {
    let tmp = tmp();
    let work = tmp.path().join("work");
    write(&work.join("app/package.json"), 2);
    write(&work.join("app/pnpm-lock.yaml"), 3);
    write(&work.join("app/src/main.ts"), 10);
    write(&work.join("app/node_modules/x/index.js"), 100);
    Bench { work, tmp }
}

fn zones(zones: &[(&Path, RuleId)]) -> Classifier {
    let zone = |(path, rule): &(&Path, RuleId)| Zone {
        path: path.components().collect(),
        category: Some(Category::Other),
        owner: None,
        child_owner: false,
        tool_homes: false,
        rule: *rule,
    };
    Classifier::new(zones.iter().map(zone).collect())
}

fn now() -> i64 {
    ScanOptions::default().now_ms
}

impl Bench {
    fn at(&self, below: &str) -> PathBuf {
        self.work.join(below).components().collect()
    }

    fn scan_with(&self, classifier: Classifier) -> Index {
        scan(&self.work, classifier, &[], &ScanOptions::default(), &AtomicBool::new(false), &mut |_, _| {}).unwrap()
    }

    fn scan(&self) -> Index {
        self.scan_with(zones(&[]))
    }

    fn id(&self, index: &Index, below: &str) -> NodeId {
        let path = if below.is_empty() { self.work.clone() } else { self.at(below) };
        (0..index.len() as u32).map(NodeId).find(|&id| index.path(id).as_ref() == Some(&path)).unwrap()
    }

    fn holding(&self) -> Holding {
        Holding::at(self.tmp.path().join("Held"))
    }

    fn held(&self) -> Vec<HeldItem> {
        let (held, settled) = self.holding().open(now()).unwrap();
        assert!(settled.is_empty(), "{settled:?}");
        held
    }

    fn remove_with(&self, index: &mut Index, below: &[&str], classifier: &Classifier) -> Vec<Outcome> {
        let items: Vec<NodeId> = below.iter().map(|path| self.id(index, path)).collect();
        let mut told = Vec::new();
        let done = remove(index, &items, classifier, &|_| self.holding(), now(), None, &mut |id, outcome| told.push((id, outcome.clone())));
        assert_eq!(told, done, "each result is told as it happens");
        done.into_iter().map(|(_, outcome)| outcome).collect()
    }

    fn remove(&self, index: &mut Index, below: &[&str]) -> Vec<Outcome> {
        self.remove_with(index, below, &zones(&[]))
    }
}

fn refused(why: &str) -> Vec<Outcome> {
    vec![Outcome::Refused { why: why.into() }]
}

const CHANGED: &str = "It changed since the scan. Scan again.";
const NO_PROOF: &str = "The proof that made it safe is gone. Scan again.";
const NOT_THERE: &str = "It is no longer there.";

#[test]
fn a_safe_item_moves_and_is_marked_gone() {
    let b = proj();
    let mut i = b.scan();
    let id = b.id(&i, "app/node_modules");
    let before = snapshot(&b.at("app/node_modules"));
    assert_eq!(b.remove(&mut i, &["app/node_modules"]), [Outcome::Moved { held: 1 }]);
    assert!(!b.at("app/node_modules").exists());
    assert!(b.at("app/src/main.ts").exists() && b.at("app/package.json").exists());
    assert!(i.info(id).unwrap().gone);
    let held = b.held();
    assert_eq!((held.len(), held[0].verdict, held[0].name.as_str()), (1, Verdict::Safe, "node_modules"));
    assert_eq!(held[0].reason, memoger_core::explain::explain(&i, id).unwrap().reason);
    assert_eq!((held[0].size, held[0].frees), (i.info(id).unwrap().disk_size, i.info(id).unwrap().frees));
    b.holding().restore(1, now()).unwrap();
    assert_eq!(snapshot(&b.at("app/node_modules")), before);
}

#[test]
fn review_items_move_too() {
    let b = proj();
    let mut i = b.scan();
    assert_eq!(b.remove(&mut i, &["app/src"]), [Outcome::Moved { held: 1 }]);
    assert!(!b.at("app/src").exists());
    assert_eq!(b.held()[0].verdict, Verdict::Review);
}

#[test]
fn keep_links_and_the_scan_root_are_refused() {
    let b = proj();
    write(&b.at("app/vendor/part.dll"), 5);
    write(&b.at("elsewhere/keep.txt"), 5);
    junction(&b.at("app/j"), &b.at("elsewhere"));
    let system = zones(&[(&b.at("app/vendor"), RuleId::System)]);
    let mut i = b.scan_with(system.clone());
    let before = snapshot(&b.work);
    let done = b.remove_with(&mut i, &["", "app/vendor", "app/vendor/part.dll", "app/j"], &system);
    assert_eq!(done.len(), 4);
    assert!(done.iter().all(|outcome| matches!(outcome, Outcome::Refused { .. })), "{done:?}");
    assert!(done.contains(&Outcome::Refused { why: "A link. Memoger never removes links.".into() }));
    // A folder nothing vouches for would have taken the part along.
    let kept = format!("It holds something that must be kept: {}.", b.at("app/vendor").display());
    assert_eq!(b.remove_with(&mut i, &["app"], &system), refused(&kept));
    assert_eq!(snapshot(&b.work), before);
}

#[test]
fn an_item_whose_proof_is_gone_is_refused() {
    let b = proj();
    let mut i = b.scan();
    std::fs::remove_file(b.at("app/pnpm-lock.yaml")).unwrap();
    assert_eq!(b.remove(&mut i, &["app/node_modules"]), refused(NO_PROOF));
    // The proof stands beside node_modules, not beside what is in it: it is looked for there.
    assert_eq!(b.remove(&mut i, &["app/node_modules/x"]), refused(NO_PROOF));
    assert!(b.at("app/node_modules/x/index.js").exists());
}

#[test]
fn a_folder_scanned_alone_is_proven_again_from_above() {
    let b = proj();
    let whole = b.scan();
    let folder = b.id(&whole, "app/node_modules");
    let alone = || {
        let opts = ScanOptions { above: whole.inherited(folder), ..ScanOptions::default() };
        let none = &AtomicBool::new(false);
        scan(&b.at("app/node_modules"), zones(&[]), &[], &opts, none, &mut |_, _| {}).unwrap()
    };
    let mut i = alone();
    std::fs::rename(b.at("app/pnpm-lock.yaml"), b.at("app/hidden")).unwrap();
    assert_eq!(b.remove(&mut i, &["app/node_modules/x"]), refused(NO_PROOF));
    std::fs::rename(b.at("app/hidden"), b.at("app/pnpm-lock.yaml")).unwrap();
    assert_eq!(b.remove(&mut i, &["app/node_modules/x"]), [Outcome::Moved { held: 1 }]);
}

#[test]
fn an_item_that_changed_is_refused() {
    let b = proj();
    let mut i = b.scan();
    write(&b.at("app/node_modules/x/new.js"), 0);
    assert_eq!(b.remove(&mut i, &["app/node_modules"]), refused(CHANGED), "one more file");
    std::fs::remove_file(b.at("app/node_modules/x/new.js")).unwrap();
    write(&b.at("app/node_modules/x/index.js"), 101);
    assert_eq!(b.remove(&mut i, &["app/node_modules"]), refused(CHANGED), "as many files, another size");
    write(&b.at("app/src/main.ts"), 11);
    assert_eq!(b.remove(&mut i, &["app/src/main.ts"]), refused(CHANGED));
    assert!(b.at("app/node_modules").exists() && b.at("app/src/main.ts").exists());
}

#[test]
fn a_file_saved_again_at_the_same_size_is_refused() {
    let b = proj();
    let mut i = b.scan();
    let file = std::fs::OpenOptions::new().write(true).open(b.at("app/src/main.ts")).unwrap();
    file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(60)).unwrap();
    drop(file);
    assert_eq!(b.remove(&mut i, &["app/src/main.ts"]), refused(CHANGED));
}

#[test]
fn an_item_replaced_by_a_link_is_refused() {
    let b = proj();
    write(&b.at("elsewhere/x/index.js"), 100);
    let mut i = b.scan();
    std::fs::remove_dir_all(b.at("app/node_modules")).unwrap();
    junction(&b.at("app/node_modules"), &b.at("elsewhere"));
    assert_eq!(b.remove(&mut i, &["app/node_modules"]), refused("It is now a link to another place."));
    assert!(b.at("elsewhere/x/index.js").exists());
}

#[test]
fn a_folder_above_replaced_by_a_link_is_refused() {
    // The same names and sizes are found through the link, but they are another project's.
    let b = proj();
    let mut i = b.scan();
    std::fs::rename(b.at("app"), b.at("other")).unwrap();
    junction(&b.at("app"), &b.at("other"));
    assert!(b.at("app/node_modules/x/index.js").exists(), "seen through the link");
    assert_eq!(b.remove(&mut i, &["app/node_modules"]), refused("A folder above it is a link to another place."));
    assert!(b.at("other/node_modules/x/index.js").exists());
}

#[test]
fn an_item_of_another_kind_is_refused() {
    let b = proj();
    let mut i = b.scan();
    std::fs::remove_dir_all(b.at("app/src")).unwrap();
    write(&b.at("app/src"), 10);
    let other_kind = "It is not the same kind of thing as when it was scanned.";
    assert_eq!(b.remove(&mut i, &["app/src"]), refused(other_kind));
    assert!(b.at("app/src").exists());
}

#[test]
fn an_item_that_is_gone_is_refused() {
    let b = proj();
    let mut i = b.scan();
    std::fs::remove_dir_all(b.at("app/src")).unwrap();
    assert_eq!(b.remove(&mut i, &["app/src"]), refused(NOT_THERE));
    std::fs::remove_dir_all(b.at("app")).unwrap();
    assert_eq!(b.remove(&mut i, &["app/node_modules/x"]), refused(NOT_THERE));
    let nobody = remove(&mut i, &[NodeId(9_999)], &zones(&[]), &|_| b.holding(), now(), None, &mut |_, _| {});
    assert_eq!(nobody, [(NodeId(9_999), Outcome::Refused { why: NOT_THERE.into() })]);
}

#[test]
fn a_verdict_that_became_keep_is_refused() {
    let b = proj();
    let mut i = b.scan();
    let done = b.remove_with(&mut i, &["app/node_modules"], &zones(&[(&b.at("app"), RuleId::System)]));
    assert!(matches!(&done[..], [Outcome::Refused { why }] if why.starts_with("It must be kept: Part of Windows.")), "{done:?}");
}

#[test]
fn a_folder_that_now_holds_an_installed_program_is_refused() {
    let b = proj();
    write(&b.at("app/tools/quest/quest.exe"), 9);
    let mut i = b.scan();
    let quest = b.at("app/tools/quest");
    let done = b.remove_with(&mut i, &["app/tools"], &zones(&[(&quest, RuleId::InstalledProgram)]));
    assert_eq!(done, refused(&format!("It holds something that must be kept: {}.", quest.display())));
    assert!(quest.join("quest.exe").exists());
}

#[test]
fn an_item_inside_another_chosen_item_is_included_once() {
    let b = proj();
    let mut i = b.scan();
    // Asked for in the wrong order, and twice.
    let done = b.remove(&mut i, &["app/node_modules", "app", "app"]);
    assert_eq!(done, [Outcome::Moved { held: 1 }, Outcome::Refused { why: "Already included with app.".into() }]);
    assert_eq!(b.held().len(), 1);
    assert!(b.holding().item_path(1).join("app/node_modules/x/index.js").exists());
}

#[test]
fn an_item_inside_one_that_did_not_move_still_gets_its_turn() {
    let b = proj();
    let mut i = b.scan();
    let open = lock(&b.at("app/src/main.ts"));
    let done = b.remove(&mut i, &["app", "app/node_modules"]);
    drop(open);
    assert!(matches!(done[..], [Outcome::Skipped { .. }, Outcome::Moved { held: _ }]), "{done:?}");
    assert!(b.at("app/src/main.ts").exists() && !b.at("app/node_modules").exists());
}

#[test]
fn a_skipped_item_does_not_stop_the_others() {
    let b = proj();
    let mut i = b.scan();
    let src = b.id(&i, "app/src");
    let before = snapshot(&b.at("app/src"));
    let open = lock(&b.at("app/src/main.ts"));
    let done = b.remove(&mut i, &["app/src", "app/node_modules"]);
    drop(open);
    let why = "Windows would not let it move: a program is using something inside it, or permission is missing.";
    assert!(done.contains(&Outcome::Skipped { why: why.into() }), "{done:?}");
    assert!(done.iter().any(|outcome| matches!(outcome, Outcome::Moved { .. })), "{done:?}");
    assert_eq!(snapshot(&b.at("app/src")), before);
    assert!(!b.at("app/node_modules").exists());
    assert!(!i.info(src).unwrap().gone, "it is still listed");
}

#[test]
fn a_holding_folder_memoger_will_not_use_moves_nothing() {
    let b = proj();
    write(&b.at("elsewhere/keep.txt"), 1);
    junction(b.holding().folder(), &b.at("elsewhere"));
    let mut i = b.scan();
    let before = snapshot(&b.work);
    let why = "The holding folder on this drive is a link or was made by another account, so Memoger will not use it.";
    assert_eq!(b.remove(&mut i, &["app/node_modules"]), refused(why));
    assert_eq!(snapshot(&b.work), before);
}

#[test]
fn nothing_moves_when_every_item_is_refused() {
    let b = proj();
    let mut i = b.scan();
    std::fs::remove_file(b.at("app/pnpm-lock.yaml")).unwrap();
    write(&b.at("app/src/main.ts"), 11);
    let before = snapshot(&b.work);
    let done = b.remove(&mut i, &["app/node_modules", "app/src", ""]);
    assert!(done.len() == 3 && done.iter().all(|outcome| matches!(outcome, Outcome::Refused { .. })), "{done:?}");
    assert_eq!(snapshot(&b.work), before);
    assert!(!b.holding().folder().exists());
}

#[test]
fn what_it_frees_counts_names_outside_the_scan() {
    let b = proj();
    // Large enough to take space of its own on the disk.
    write(&b.tmp.path().join("store/big"), 100_000);
    std::fs::hard_link(b.tmp.path().join("store/big"), b.at("app/node_modules/x/big")).unwrap();
    let mut i = b.scan();
    assert_eq!(b.remove(&mut i, &["app/node_modules"]), [Outcome::Moved { held: 1 }]);
    let held = &b.held()[0];
    assert!(held.size >= 100_000 && held.frees < 100_000, "{held:?}");
}
