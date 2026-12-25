//! "Free up 200 GB more": which Safe items to put on the removal list for that.
//!
//! Only Safe items are ever chosen. The figures are the ones the review shows for the same
//! list, shared files included.

use std::collections::BTreeSet;

use crate::frees::{link_counts, settle};
use crate::index::{Index, NONE, NodeId, NodeKind};
use crate::query::untouched;
use crate::rules::Verdict;

/// What to look at when Safe items are not enough: this large, and this long untouched.
const SUGGEST_BYTES: u64 = 1 << 30;
const SUGGEST_DAYS: u32 = 365;
const SUGGESTIONS: usize = 20;

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Safe items to add to the list, in the order they were chosen.
    pub add: Vec<NodeId>,
    /// What the list frees as it is, and with `add`.
    pub listed: u64,
    pub total: u64,
    /// How far `total` stays below the goal.
    pub short: u64,
    /// Packages shared between projects: they leave the disk only when all of these go.
    pub shared: Option<Together>,
    /// Review items to look at when there is a shortfall. Never added by the plan.
    pub review: Vec<NodeId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Together {
    pub items: Vec<NodeId>,
    /// What they free on top of the plan's total.
    pub frees: u64,
}

/// Plans freeing `goal` bytes in all. `list` is what the review would really move.
pub fn plan(index: &Index, list: &[NodeId], goal: u64, now_ms: i64) -> Plan {
    let nodes = index.nodes();
    let count = nodes.len();
    // A folder something was moved out of is not what the scan saw: moving it would be refused.
    let mut disturbed = vec![false; count];
    for id in (1..count).rev() {
        disturbed[id] |= nodes[id].is_gone();
        disturbed[nodes[id].parent as usize] |= disturbed[id];
    }
    let mut on_list = vec![false; count];
    for item in list {
        on_list[item.0 as usize] = true;
    }
    for id in 1..count {
        on_list[id] |= on_list[nodes[id].parent as usize];
    }
    let safe = |id: u32| index.verdict(id) == Verdict::Safe;
    let topmost = |id: u32| nodes[id as usize].parent == 0 || !safe(nodes[id as usize].parent);
    let candidates: Vec<NodeId> = (1..count as u32)
        .filter(|&id| safe(id) && topmost(id) && !disturbed[id as usize] && !on_list[id as usize])
        .filter(|&id| nodes[id as usize].kind() != NodeKind::Link)
        .map(NodeId)
        .collect();

    // Group 0 is the list, group n the candidate before it in number.
    let numbered = candidates.iter().enumerate().map(|(at, &id)| (id, at as u32 + 1));
    let items: Vec<(NodeId, u32)> = numbered.chain(list.iter().map(|&id| (id, 0))).collect();
    let settled = settle(index, &items, candidates.len() + 1, link_counts(index));
    let listed = settled.alone[0];
    // What each frees now, given what is chosen: it grows when it becomes the last holder of
    // a shared file.
    let mut gain = settled.alone;
    let mut waiting: Vec<(u64, Vec<u32>)> = Vec::new();
    for (bytes, mut groups) in settled.spread {
        groups.retain(|&group| group != 0);
        if let [last] = groups[..] { gain[last as usize] += bytes } else { waiting.push((bytes, groups)) }
    }
    let mut files_of: Vec<Vec<u32>> = vec![Vec::new(); gain.len()];
    for (file, (_, groups)) in waiting.iter().enumerate() {
        groups.iter().for_each(|&group| files_of[group as usize].push(file as u32));
    }

    let mut open: BTreeSet<(u64, u32)> =
        (1..gain.len() as u32).map(|group| (gain[group as usize], group)).filter(|(bytes, _)| *bytes > 0).collect();
    let (mut add, mut total) = (Vec::new(), listed);
    while total < goal {
        // The smallest that covers what is left, or else the largest there is.
        let enough = open.range((goal - total, 0)..).next().copied();
        let Some((bytes, group)) = enough.or_else(|| open.last().copied()) else { break };
        open.remove(&(bytes, group));
        add.push(candidates[group as usize - 1]);
        total += bytes;
        gain[group as usize] = 0;
        for &file in &files_of[group as usize] {
            let (bytes, groups) = &mut waiting[file as usize];
            groups.retain(|&other| other != group);
            if let [last] = groups[..] {
                let gained = &mut gain[last as usize];
                open.remove(&(*gained, last));
                *gained += *bytes;
                open.insert((*gained, last));
                groups.clear();
            }
        }
    }

    waiting.retain(|(_, groups)| !groups.is_empty());
    let holders: BTreeSet<u32> = waiting.iter().flat_map(|(_, groups)| groups.iter().copied()).collect();
    let shared = (!holders.is_empty()).then(|| Together {
        items: holders.iter().map(|&group| candidates[group as usize - 1]).collect(),
        frees: waiting.iter().map(|(bytes, _)| bytes).sum::<u64>() + holders.iter().map(|&group| gain[group as usize]).sum::<u64>(),
    });

    let short = goal.saturating_sub(total);
    let mut review = Vec::new();
    if short > 0 {
        review = untouched(index, SUGGEST_BYTES, SUGGEST_DAYS, now_ms / 1000);
        review.retain(|id| {
            let at = id.0 as usize;
            index.verdict(id.0) == Verdict::Review && !disturbed[at] && !on_list[at] && nodes[at].parent != NONE
        });
        review.sort_by_key(|id| std::cmp::Reverse(nodes[id.0 as usize].disk_size));
        review.truncate(SUGGESTIONS);
    }
    Plan { add, listed, total, short, shared, review }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{Tree, aged, dir, file, find, ruled};
    use crate::frees::frees_together;
    use crate::rules::{RuleId, Verdict};

    const NOW: i64 = 1_797_984_000_000;
    const GB: u64 = 1 << 30;

    /// Four caches of 5, 3, 2 and 1 bytes, a kept folder, two films and some notes.
    fn caches() -> Index {
        let zone = |name: &str| ruled(&format!(r"C:\{name}"), RuleId::PackageCache);
        let mut t = Tree::new(r"C:\", vec![zone("five"), zone("three"), zone("two"), zone("one"), ruled(r"C:\Windows", RuleId::System)]);
        let old = |entry| aged(entry, NOW, 500, 500);
        let names = ["five", "three", "two", "one", "Windows", "films"];
        t.list(r"C:\", names.iter().map(|name| old(dir(name, 0))).chain([old(file("notes.txt", 0, 4))]).collect());
        for (name, bytes) in [("five", 5), ("three", 3), ("two", 2), ("one", 1), ("Windows", 9 * GB)] {
            t.list(&format!(r"C:\{name}"), vec![old(file("f", 0, bytes))]);
        }
        t.list(r"C:\films", vec![old(file("old.mp4", 0, 3 * GB)), aged(file("new.mp4", 0, 5 * GB), NOW, 2, 2)]);
        t.finish_at(&[], NOW)
    }

    fn at(index: &Index, paths: &[&str]) -> Vec<NodeId> {
        paths.iter().map(|path| find(index, path)).collect()
    }

    /// The plan, checked against the figure the review would show.
    fn planned(index: &Index, list: &[&str], goal: u64) -> Plan {
        let list = at(index, list);
        let plan = plan(index, &list, goal, NOW);
        let whole: Vec<NodeId> = list.iter().chain(&plan.add).copied().collect();
        assert_eq!(plan.total, frees_together(index, &whole, None), "the review's own figure");
        assert_eq!(plan.listed, frees_together(index, &list, None));
        assert_eq!(plan.short, goal.saturating_sub(plan.total));
        assert!(plan.add.iter().all(|&id| index.info(id).unwrap().verdict == Verdict::Safe));
        if let Some(shared) = &plan.shared {
            let all: Vec<NodeId> = whole.iter().chain(&shared.items).copied().collect();
            assert_eq!(shared.frees, frees_together(index, &all, None) - plan.total);
            assert!(shared.items.iter().all(|&id| index.info(id).unwrap().verdict == Verdict::Safe));
        }
        plan
    }

    #[test]
    fn a_small_goal_takes_the_smallest_item_that_covers_it() {
        let i = caches();
        assert_eq!(planned(&i, &[], 1).add, at(&i, &[r"C:\one"]));
        assert_eq!(planned(&i, &[], 3).add, at(&i, &[r"C:\three"]));
        assert_eq!(planned(&i, &[], 4).add, at(&i, &[r"C:\five"]));
    }

    #[test]
    fn a_larger_goal_takes_the_largest_first_and_no_more_than_needed_at_the_end() {
        let i = caches();
        let plan = planned(&i, &[], 7);
        assert_eq!(plan.add, at(&i, &[r"C:\five", r"C:\two"]));
        assert_eq!((plan.total, plan.short), (7, 0));
        assert!(plan.review.is_empty(), "nothing else is needed");
    }

    #[test]
    fn what_is_on_the_list_counts_first() {
        let i = caches();
        let plan = planned(&i, &[r"C:\notes.txt", r"C:\two"], 7);
        assert_eq!((plan.listed, plan.add), (6, at(&i, &[r"C:\one"])));
        let plan = planned(&i, &[r"C:\five"], 5);
        assert_eq!((plan.add.len(), plan.total, plan.short), (0, 5, 0));
    }

    #[test]
    fn a_shortfall_is_exact_and_untouched_review_items_are_only_suggested() {
        let i = caches();
        let plan = planned(&i, &[], GB);
        assert_eq!((plan.add.len(), plan.total, plan.short), (4, 11, GB - 11));
        // Not what is new, and not what must be kept.
        assert_eq!(plan.review, at(&i, &[r"C:\films\old.mp4"]));
        // Nor what is on the list already, itself or with the folder around it.
        assert!(planned(&i, &[r"C:\films"], 20 * GB).review.is_empty());
    }

    #[test]
    fn what_was_moved_already_is_skipped() {
        let mut i = caches();
        i.mark_gone(find(&i, r"C:\five"));
        i.mark_gone(find(&i, r"C:\three\f"));
        i.mark_gone(find(&i, r"C:\films\old.mp4"));
        // `three` is not what the scan saw any more: moving it would be refused.
        let plan = planned(&i, &[], GB);
        assert_eq!((plan.add, plan.total), (at(&i, &[r"C:\two", r"C:\one"]), 3));
        assert!(plan.review.is_empty());
    }

    /// A store and two projects sharing 100 bytes; each project has a little of its own.
    fn sharing() -> Index {
        let mut t = Tree::new(r"C:\", vec![ruled(r"C:\store", RuleId::PackageCache)]);
        t.list(r"C:\", vec![dir("store", 0), dir("p1", 0), dir("p2", 0)]).list(r"C:\store", vec![file("f", 7, 100)]);
        for (path, own) in [(r"C:\p1", 6), (r"C:\p2", 8)] {
            t.list(path, vec![file("package.json", 0, 0), dir(".git", 0), dir("node_modules", 0)]);
            t.list(&format!(r"{path}\node_modules"), vec![file("f", 7, 100), file("own", 0, own)]);
        }
        t.finish(&[r"C:\store"])
    }

    #[test]
    fn shared_packages_are_offered_separately() {
        let i = sharing();
        let plan = planned(&i, &[], 8);
        assert_eq!((&plan.add, plan.total), (&at(&i, &[r"C:\p2\node_modules"]), 8));
        // The store and the other project have to go too before the shared 100 bytes leave.
        let shared = plan.shared.unwrap();
        assert_eq!((shared.items, shared.frees), (at(&i, &[r"C:\store", r"C:\p1\node_modules"]), 106));
    }

    #[test]
    fn the_last_holder_of_shared_packages_frees_them() {
        let i = sharing();
        let plan = planned(&i, &[r"C:\store", r"C:\p1\node_modules"], 107);
        assert_eq!((plan.listed, plan.add, plan.total), (6, at(&i, &[r"C:\p2\node_modules"]), 114));
        assert!(plan.shared.is_none());
    }

    #[test]
    fn a_listed_item_inside_a_safe_folder_is_not_counted_twice() {
        let i = caches();
        let plan = planned(&i, &[r"C:\five\f"], 6);
        assert_eq!((plan.add, plan.total), (at(&i, &[r"C:\one"]), 6));
    }

    #[test]
    fn the_total_matches_the_review_on_a_tangle_of_shared_files() {
        let mut t = Tree::new(r"C:\", (0..8).map(|n| ruled(&format!(r"C:\c{n}"), RuleId::PackageCache)).collect());
        t.list(r"C:\", (0..8).map(|n| dir(&format!("c{n}"), 0)).collect());
        let mut pick = 99u64;
        for n in 0..8 {
            let entries = (0..30).map(|k| {
                pick = pick.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let id = 1 + (pick >> 33) % 70;
                file(&format!("f{k}"), id, id)
            });
            t.list(&format!(r"C:\c{n}"), entries.collect());
        }
        let i = t.finish(&[]);
        for goal in [1, 50, 200, 700, 1500, 9999] {
            planned(&i, &[], goal);
            planned(&i, &[r"C:\c3", r"C:\c5\f1"], goal);
        }
    }
}
