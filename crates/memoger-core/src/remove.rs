//! Moves chosen items into the holding area, after reading each one again from the drive.
//!
//! A scan is minutes or hours old when the owner confirms. Nothing it said is trusted then:
//! the item, everything in it and the folders above it are listed again and judged afresh.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use serde::Serialize;

use crate::duplicates::Duplicates;
use crate::explain::explain;
use crate::frees::frees_on_disk;
use crate::holding::{HoldError, Holding, NewItem};
use crate::index::{Index, NodeId, NodeKind};
use crate::rules::Verdict;
use crate::scan::{ScanOptions, scan_with};
use crate::winfs::read_dir_raw;
use crate::zone::Classifier;

const NOT_THERE: &str = "It is no longer there.";
const CHANGED: &str = "It changed since the scan. Scan again.";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Outcome {
    Moved { held: u64 },
    /// Windows refused the move; the item is where it was.
    Skipped { why: String },
    /// Memoger refused; the item is where it was.
    Refused { why: String },
}

/// Reads the item again from the drive, through the scanner, and judges it afresh.
/// `Err` holds the words to show.
///
/// It starts at the root of the drive and lists only the folders on the way to the item, and
/// the item itself. So the proof beside a folder further up is looked for again, and a folder
/// above the item that has become a link is noticed instead of followed.
pub fn recheck(index: &Index, id: NodeId, classifier: &Classifier, now_ms: i64) -> Result<(), String> {
    let (Some(then), Some(path)) = (index.info(id), index.path(id)) else { return Err(NOT_THERE.into()) };
    let drive = path.ancestors().last().unwrap_or(&path);
    let reader = |dir: &Path| {
        if path.starts_with(dir) || dir.starts_with(&path) { read_dir_raw(dir) } else { Ok(Vec::new()) }
    };
    let opts = ScanOptions { threads: 2, now_ms, ..ScanOptions::default() };
    let fresh = scan_with(&reader, drive, classifier.clone(), &[], &opts, &AtomicBool::new(false), &mut |_, _| {})
        .map_err(|_| "Windows did not let Memoger read the drive.")?;

    let mut at = fresh.root();
    for step in path.strip_prefix(drive).unwrap_or(&path).iter() {
        let above = fresh.info(at).ok_or(NOT_THERE)?;
        if above.kind == NodeKind::Link {
            return Err("A folder above it is a link to another place.".into());
        }
        if above.unreadable {
            return Err("Windows did not let Memoger read a folder above it.".into());
        }
        let found = fresh.children(at).iter().find(|&&child| fresh.path(child).is_some_and(|path| path.file_name() == Some(step)));
        at = *found.ok_or(NOT_THERE)?;
    }

    let (Some(now), Some(explained)) = (fresh.info(at), explain(&fresh, at)) else { return Err(NOT_THERE.into()) };
    if now.kind == NodeKind::Link {
        return Err("It is now a link to another place.".into());
    }
    if now.kind != then.kind {
        return Err("It is not the same kind of thing as when it was scanned.".into());
    }
    if now.verdict == Verdict::Keep {
        return Err(format!("It must be kept: {}", explained.reason));
    }
    if let Some(why) = explained.cannot_remove {
        return Err(why);
    }
    if then.verdict == Verdict::Safe && now.verdict != Verdict::Safe {
        return Err("The proof that made it safe is gone. Scan again.".into());
    }
    // A folder's own dates move for reasons that do not matter; a file's say it was written.
    let saved_again = now.kind == NodeKind::File && now.modified_ms != then.modified_ms;
    if (now.item_count, now.logical_size) != (then.item_count, then.logical_size) || saved_again {
        return Err(CHANGED.into());
    }
    Ok(())
}

/// Checks each item again and moves it into `holding_for(its path)`. An item is taken before
/// anything inside it; what is inside one that moved is `Refused` as already included. A moved
/// item is marked gone. With `known` duplicates, items that together would take the last copy of
/// a set are refused, and the copy that stays is looked at just before another one moves.
pub fn remove(
    index: &mut Index,
    items: &[NodeId],
    classifier: &Classifier,
    holding_for: &dyn Fn(&Path) -> Holding,
    now_ms: i64,
    known: Option<&Duplicates>,
    on_done: &mut dyn FnMut(NodeId, &Outcome),
) -> Vec<(NodeId, Outcome)> {
    let mut items = items.to_vec();
    // A folder's id is lower than that of anything inside it.
    items.sort_unstable();
    items.dedup();
    let blocked = known.map(|known| known.blocked(index, &items)).unwrap_or_default();
    let mut done: Vec<(NodeId, Outcome)> = Vec::new();
    for &id in &items {
        let outcome = match moved_around(index, id, &done) {
            Some(name) => Outcome::Refused { why: format!("Already included with {name}.") },
            None => match blocked.get(&id) {
                Some(why) => Outcome::Refused { why: why.clone() },
                None => {
                    let copy_stays = |index: &Index| known.map_or(Ok(()), |known| known.copy_stays(index, &items, id));
                    remove_one(index, id, classifier, holding_for, now_ms, &copy_stays)
                }
            },
        };
        on_done(id, &outcome);
        done.push((id, outcome));
    }
    done
}

/// The name of the item moved just now that holds this one.
fn moved_around(index: &Index, id: NodeId, done: &[(NodeId, Outcome)]) -> Option<String> {
    let mut above = index.info(id)?.parent;
    while let Some(at) = above {
        let info = index.info(at)?;
        if done.iter().any(|(moved, outcome)| *moved == at && matches!(outcome, Outcome::Moved { .. })) {
            return Some(info.name);
        }
        above = info.parent;
    }
    None
}

fn remove_one(
    index: &mut Index,
    id: NodeId,
    classifier: &Classifier,
    holding_for: &dyn Fn(&Path) -> Holding,
    now_ms: i64,
    copy_stays: &dyn Fn(&Index) -> Result<(), String>,
) -> Outcome {
    let refused = |why: String| Outcome::Refused { why };
    let (Some(info), Some(path), Some(explained)) = (index.info(id), index.path(id), explain(index, id)) else {
        return refused(NOT_THERE.into());
    };
    if let Some(why) = explained.cannot_remove {
        return refused(why);
    }
    if let Err(why) = recheck(index, id, classifier, now_ms).and_then(|()| copy_stays(index)) {
        return refused(why);
    }
    let item = NewItem {
        from: &path,
        is_dir: info.kind == NodeKind::Dir,
        size: info.disk_size,
        frees: frees_on_disk(index, &[id]),
        verdict: info.verdict,
        reason: &explained.reason,
    };
    match holding_for(&path).hold(item, now_ms) {
        Ok(held) => {
            index.mark_gone(id);
            Outcome::Moved { held: held.id }
        }
        Err(error @ HoldError::InUse(_)) => Outcome::Skipped { why: error.to_string() },
        Err(error) => refused(error.to_string()),
    }
}
