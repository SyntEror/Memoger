//! The verdict on every item: which row of the rule table decides for it.
//!
//! `judge` runs once, when a scan finishes and every size is settled. The default is Review.
//! Safe needs a known location with documentation behind it, proof beside the folder, or the
//! maker's own cache tag; and anything that must be kept, or that syncs to the cloud, wins
//! over all three.

use std::collections::HashMap;
use std::path::Path;

use rayon::prelude::*;

use crate::index::{Arena, NONE, NodeKind, Witness};
use crate::rules::{Markers, RuleId, Verdict, build_output, may_be_build_output};
use crate::zone::{OwnerKind, SYSTEM_ROOT_FILES};

const WEEK_S: u32 = 7 * 86_400;
/// How many of the things that cost a folder its Safe verdict are remembered.
const WITNESSES: usize = 5;

/// Something in the folder, at any depth, was created or changed in the last seven days.
const FRESH: u8 = 1;
/// Something in the folder, at any depth, is a folder Windows would not list.
const UNREAD: u8 = 2;
/// In a Temp folder: this folder is, or is part of, one thing that is still in use. Whatever
/// sits directly in Temp is one thing (a clone, an unpacked program): how old one part of it
/// is says nothing about whether the rest needs it.
const IN_USE: u8 = 4;

/// Gives every item its rule. `IndexBuilder::finish` calls it once every size is settled.
pub(crate) fn judge(arena: &mut Arena, now_s: u32) {
    let count = arena.nodes.len();
    let cutoff = now_s.saturating_sub(WEEK_S);

    // Children have higher ids than their parent, so one pass from the end folds each item's
    // dates into every folder around it. A missing date is never "old".
    let mut holds = vec![0u8; count];
    for id in (0..count).rev() {
        let node = &arena.nodes[id];
        if node.created == 0 || node.modified == 0 || node.created > cutoff || node.modified > cutoff {
            holds[id] |= FRESH;
        }
        if node.is_unreadable() {
            holds[id] |= UNREAD;
        }
        if node.parent != NONE {
            holds[node.parent as usize] |= holds[id];
        }
    }

    for id in 0..count {
        let node = &arena.nodes[id];
        if node.kind() != NodeKind::Dir {
            continue;
        }
        let ctx = &arena.dirs[node.dir as usize].ctx;
        if ctx.rule != RuleId::Temp || ctx.zone_root {
            continue;
        }
        let around = if node.parent == NONE { arena.root_in_use } else { holds[node.parent as usize] & IN_USE != 0 };
        if around || holds[id] & (FRESH | UNREAD) != 0 {
            holds[id] |= IN_USE;
        }
    }

    // Parents first, so each item can ask what its folder turned out to be.
    let mut rules: Vec<u8> = Vec::with_capacity(count);
    let mut beside = (NONE, Markers::default());
    for id in 0..count as u32 {
        let rule = decide(arena, &rules, &holds, &mut beside, id);
        rules.push(rule as u8);
    }
    arena.rules = rules;
    stop_folders_holding_something_unsafe(arena);
    stop_folders_a_link_points_into(arena);
    // Which folders hold something that must be kept. From the end, so each folder is told
    // before the folder around it, and ends up with the first such thing in scan order.
    for id in (1..count as u32).rev() {
        let node = &arena.nodes[id as usize];
        let keep = RuleId::from_u8(arena.rules[id as usize]).verdict() == Verdict::Keep;
        let kept = if keep { id } else if node.dir != NONE { arena.dirs[node.dir as usize].kept } else { NONE };
        if kept != NONE {
            let above = arena.nodes[node.parent as usize].dir as usize;
            arena.dirs[above].kept = kept;
        }
    }
}

/// Whether a folder in Temp is part of something in use, for a scan of that folder alone, which
/// cannot see the rest of it. The same answer `judge` came to.
pub(crate) fn in_use_around(arena: &Arena, id: u32) -> bool {
    let around = arena.nodes[id as usize].parent;
    if around == NONE {
        return arena.root_in_use;
    }
    let ctx = &arena.dirs[arena.nodes[around as usize].dir as usize].ctx;
    ctx.rule == RuleId::Temp && !ctx.zone_root && RuleId::from_u8(arena.rules[around as usize]).verdict() != Verdict::Safe
}

/// What a folder's listing says, from the names in it.
pub(crate) fn markers(arena: &Arena, dir: u32) -> Markers {
    let entries = arena.children(dir).iter();
    Markers::from_names(entries.map(|c| (arena.name(c.0), arena.nodes[c.0 as usize].kind() == NodeKind::Dir)))
}

/// One item's rule. The first step that matches wins, and the order is the safety: what must
/// be kept and what syncs to the cloud are asked before any proof is.
fn decide(arena: &Arena, rules: &[u8], holds: &[u8], beside: &mut (u32, Markers), id: u32) -> RuleId {
    use RuleId::*;
    let node = &arena.nodes[id as usize];
    let (kind, parent) = (node.kind(), node.parent);
    let ctx = |dir: u32| &arena.dirs[arena.nodes[dir as usize].dir as usize].ctx;
    let own = (kind == NodeKind::Dir).then(|| ctx(id));
    // The rule the item's folder carries: a folder's own, a file's or link's from its folder.
    let base = own.map_or_else(|| ctx(parent).rule, |own| own.rule);
    let above = (parent != NONE).then(|| RuleId::from_u8(rules[parent as usize]));
    let drive_root = arena.root_path.parent().is_none();

    // A link is never judged by where it points. It goes with a folder that is kept or safe.
    if kind == NodeKind::Link {
        return above.filter(|rule| rule.verdict() != Verdict::Review).unwrap_or(Link);
    }
    let name = arena.name(id);
    if kind == NodeKind::File && parent == 0 && drive_root && SYSTEM_ROOT_FILES.iter().any(|s| s.eq_ignore_ascii_case(name)) {
        return System;
    }
    // Keep beats Safe, and nothing in a cloud folder is Safe.
    if base.blocks_safe() {
        return base;
    }
    if base == Temp {
        // The Temp folder itself is never removed. Below it, age decides, of the whole thing.
        let around = if parent == NONE { arena.root_in_use } else { holds[parent as usize] & IN_USE != 0 };
        return if own.is_some_and(|own| own.zone_root) || holds[id as usize] & FRESH != 0 {
            Temp
        } else if holds[id as usize] & UNREAD != 0 {
            Unread
        } else if around {
            Temp
        } else {
            TempOld
        };
    }
    if node.is_unreadable() {
        return Unread;
    }
    // A known location says what it is.
    if !matches!(base, Default | YourFiles | Leftover) {
        return base;
    }
    // A scan of one folder alone: an earlier scan proved it from what sat beside it.
    if parent == NONE {
        if let Some(proven) = arena.root_rule {
            return proven;
        }
    }
    // Everything inside a safe folder goes with it.
    if let Some(rule) = above.filter(|rule| rule.verdict() == Verdict::Safe) {
        return rule;
    }
    let Some(own) = own else { return base };

    // Build output: by name, with its proof beside it, in a project Memoger found itself. Not
    // under `Leftover`: a program's own code can look exactly like a project.
    if parent != NONE && base != Leftover && may_be_build_output(name) {
        let holder = &arena.nodes[parent as usize];
        let project = holder.owner.checked_sub(1).map(|at| &arena.owners[at as usize]);
        let in_project = project.is_some_and(|owner| owner.kind == OwnerKind::Project && owner.confirmed)
            && holder.owner == node.owner
            && ctx(parent).detect_projects;
        if in_project {
            if beside.0 != parent {
                *beside = (parent, markers(arena, parent));
            }
            if let Some(rule) = build_output(name, &beside.1, &markers(arena, id), ctx(parent).in_repo) {
                return rule;
            }
        }
    }
    // The maker's own mark. Not on a known location, a drive, a project or a Python environment,
    // and not under `Leftover`, where nobody can say whose mark it is.
    if base != Leftover && node.is_cache_tagged() && !own.zone_root && !(parent == NONE && drive_root) {
        let inside = markers(arena, id);
        if !inside.project_marker && !inside.pyvenv_cfg {
            return CacheDirTag;
        }
    }
    base
}

/// Everything inside a Safe folder must be Safe. Where something is not, the topmost Safe
/// folder around it stops being Safe, with everything in it that was, and remembers why.
fn stop_folders_holding_something_unsafe(arena: &mut Arena) {
    let safe = |rules: &[u8], id: u32| RuleId::from_u8(rules[id as usize]).verdict() == Verdict::Safe;
    // By folder: the rule it gets, and the first few things that cost it its verdict.
    let mut stopped: HashMap<u32, (RuleId, Vec<u32>)> = HashMap::new();
    for id in 1..arena.nodes.len() as u32 {
        let parent = arena.nodes[id as usize].parent;
        if safe(&arena.rules, id) || !safe(&arena.rules, parent) {
            continue;
        }
        let mut top = parent;
        loop {
            let above = arena.nodes[top as usize].parent;
            if above == NONE || !safe(&arena.rules, above) {
                break;
            }
            top = above;
        }
        let unread = arena.rules[id as usize] == RuleId::Unread as u8;
        let (rule, witnesses) = stopped.entry(top).or_insert((RuleId::Unread, Vec::new()));
        if !unread {
            *rule = RuleId::HoldsUnsafe;
        }
        if witnesses.len() < WITNESSES {
            witnesses.push(id);
        }
    }
    let stopped: HashMap<u32, RuleId> = stopped
        .into_iter()
        .map(|(folder, (rule, witnesses))| {
            let seen = witnesses.iter().map(|&id| Witness { path: arena.path(id).to_string_lossy().into_owned(), target: None });
            arena.witnesses.insert(folder, seen.collect());
            (folder, rule)
        })
        .collect();
    rewrite(arena, &stopped);
}

/// A path as a key: lowercase, no trailing backslash.
fn key(path: &Path) -> String {
    path.to_string_lossy().trim_end_matches('\\').to_lowercase()
}

/// Where a link points, as a key. `folder` is the folder the link is in, asked for only when
/// the target is relative. `.` and `..` are resolved by text: nothing is opened. `None` for a
/// target Memoger cannot place.
// ponytail: a link on another drive, or one whose target is a volume name, is not seen; resolve volume names if that ever matters
fn target_key(target: &str, folder: impl FnOnce() -> String) -> Option<String> {
    let target = target.replace('/', "\\");
    let starts = |prefix: &str| target.get(..prefix.len()).is_some_and(|start| start.eq_ignore_ascii_case(prefix));
    let bytes = target.as_bytes();
    let full = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        target
    } else if target.is_empty() || starts(r"\\") || starts("Volume{") || starts(r"UNC\") {
        return None;
    } else if starts(r"\") {
        // From the root of the drive the link is on.
        format!("{}{target}", folder().get(..2)?)
    } else {
        format!(r"{}\{target}", folder().trim_end_matches('\\'))
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in full.split('\\') {
        match part {
            "" | "." => {}
            // Never above the drive.
            ".." => parts.truncate(parts.len().saturating_sub(1).max(1)),
            part => parts.push(part),
        }
    }
    Some(parts.join("\\").to_lowercase())
}

/// Every link the scan knows of: its own by id, then, numbered after the last item, those an
/// earlier scan handed down.
fn all_links(arena: &Arena) -> Vec<u32> {
    let handed_down = (0..arena.outside_links.len()).map(|at| (arena.nodes.len() + at) as u32);
    arena.link_targets.iter().map(|(link, _)| *link).chain(handed_down).collect()
}

/// The link an earlier scan handed down, or `None` for one of this scan.
fn handed_down(arena: &Arena, link: u32) -> Option<&Witness> {
    arena.outside_links.get((link as usize).checked_sub(arena.nodes.len())?)
}

fn witness(arena: &Arena, link: u32) -> Witness {
    handed_down(arena, link).cloned().unwrap_or_else(|| Witness {
        path: arena.path(link).to_string_lossy().into_owned(),
        target: arena.link_target(link).map(str::to_owned),
    })
}

/// Where a link itself says it points, as a key.
fn points_at(arena: &Arena, link: u32) -> Option<String> {
    match handed_down(arena, link) {
        Some(link) => target_key(link.target.as_deref()?, || {
            Path::new(&link.path).parent().map(|folder| folder.to_string_lossy().into_owned()).unwrap_or_default()
        }),
        None => target_key(arena.link_target(link)?, || {
            arena.path(arena.nodes[link as usize].parent).to_string_lossy().into_owned()
        }),
    }
}

/// Where each link is and where it points, both as keys: what a path turns into on the way.
fn turns(arena: &Arena, links: &[u32]) -> HashMap<String, String> {
    let turn = |&link: &u32| {
        let path = handed_down(arena, link).map_or_else(|| key(&arena.path(link)), |link| key(Path::new(&link.path)));
        Some((path, points_at(arena, link)?))
    };
    links.par_iter().filter_map(turn).collect()
}

/// Every place a link leads to. The path it names may itself go through a link, and that one
/// through another; whatever is on the way is needed as much as the end of it.
fn leads_to(arena: &Arena, turns: &HashMap<String, String>, link: u32) -> Vec<String> {
    /// Windows gives up on a path after 63 links.
    const TURNS: usize = 63;
    let mut places: Vec<String> = points_at(arena, link).into_iter().collect();
    while let Some(at) = places.last().filter(|_| places.len() <= TURNS) {
        let ends = at.match_indices('\\').map(|(end, _)| end).chain([at.len()]);
        let next = ends.into_iter().find_map(|end| Some(format!("{}{}", turns.get(&at[..end])?, &at[end..])));
        match next {
            Some(next) if !places.contains(&next) => places.push(next),
            _ => break,
        }
    }
    places
}

/// Whether the place `key` is the folder `folder` or something in it.
fn is_in(key: &str, folder: &str) -> bool {
    key.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// The links outside an item that lead to it or into it: those of this scan in id order,
/// then those an earlier scan handed down. The first `limit` of them, and how many there are.
pub(crate) fn links_into(arena: &Arena, id: u32, limit: usize) -> (Vec<Witness>, usize) {
    if id as usize >= arena.nodes.len() {
        return (Vec::new(), 0);
    }
    let item = key(&arena.path(id));
    // Every link by the places it leads to, sorted, so what leads into a folder stands
    // together. Built when first asked for: a review asks for a hundred items at once.
    let by_place = arena.links_by_place.get_or_init(|| {
        let links = all_links(arena);
        let turns = turns(arena, &links);
        let places = links.par_iter().flat_map_iter(|&link| leads_to(arena, &turns, link).into_iter().map(move |at| (at, link)));
        let mut places: Vec<(String, u32)> = places.collect();
        places.par_sort_unstable();
        places
    });
    let from = |start: &str| by_place.partition_point(|(place, _)| place.as_str() < start);
    let below = format!(r"{item}\");
    let at = by_place[from(&item)..].iter().take_while(|(place, _)| *place == item);
    let within = by_place[from(&below)..].iter().take_while(|(place, _)| place.starts_with(&below));
    let mut links: Vec<u32> = at.chain(within).map(|(_, link)| *link).collect();
    links.retain(|&link| handed_down(arena, link).is_some() || (link != id && !arena.is_under(link, &[id])));
    links.sort_unstable();
    links.dedup();
    (links.iter().take(limit).map(|&link| witness(arena, link)).collect(), links.len())
}

/// The links a scan of this folder alone has to know of: those that lead into it, and those
/// that lead to a folder around it, since a link inside may go out through one and back in.
pub(crate) fn links_to_hand_down(arena: &Arena, id: u32) -> Vec<Witness> {
    let item = key(&arena.path(id));
    let mut links = all_links(arena);
    let turns = turns(arena, &links);
    links.retain(|&link| {
        handed_down(arena, link).is_some() || (!arena.is_under(link, &[id]) && arena.excused_links.binary_search(&link).is_err())
    });
    let hand_down = |&link: &u32| {
        let places = leads_to(arena, &turns, link);
        let at = places.iter().rposition(|place| is_in(place, &item) || is_in(&item, place))?;
        let mut witness = witness(arena, link);
        // In its own words, unless it takes links to get here that the other scan cannot see.
        if at > 0 {
            witness.target = Some(places[at].clone());
        }
        Some(witness)
    };
    links.par_iter().filter_map(hand_down).collect()
}

/// A link from elsewhere into a Safe folder means something depends on it: the folder, and
/// everything in it, becomes Review. A link inside the same folder goes with it, and so does
/// one between two build-output folders of one project, which one install command recreates.
fn stop_folders_a_link_points_into(arena: &mut Arena) {
    if arena.link_targets.is_empty() && arena.outside_links.is_empty() {
        return;
    }
    let safe = |id: u32| RuleId::from_u8(arena.rules[id as usize]).verdict() == Verdict::Safe;
    // The topmost Safe items by path. By now nothing Safe holds anything that is not.
    let mut tops: HashMap<String, u32> = HashMap::new();
    for id in 0..arena.nodes.len() as u32 {
        let parent = arena.nodes[id as usize].parent;
        if safe(id) && (parent == NONE || !safe(parent)) {
            tops.insert(key(&arena.path(id)), id);
        }
    }
    if tops.is_empty() {
        return;
    }
    // One lookup per folder of the target's path, never a walk through a folder's children:
    // a drive with pnpm on it holds hundreds of thousands of links.
    let pointed_at = |place: &str| -> Option<u32> {
        let mut at = place;
        loop {
            if let Some(&top) = tops.get(at) {
                return Some(top);
            }
            at = &at[..at.rfind('\\')?];
        }
    };

    let mut stopped: HashMap<u32, Vec<Witness>> = HashMap::new();
    let mut excused = Vec::new();
    let links = all_links(arena);
    let turns = turns(arena, &links);
    for link in links {
        let mut folders: Vec<u32> = leads_to(arena, &turns, link).iter().filter_map(|place| pointed_at(place)).collect();
        folders.sort_unstable();
        folders.dedup();
        // The topmost Safe folder the link itself sits in. What an earlier scan saw is outside
        // this one by definition.
        let mut around = NONE;
        if handed_down(arena, link).is_none() {
            let mut at = arena.nodes[link as usize].parent;
            while at != NONE && safe(at) {
                (around, at) = (at, arena.nodes[at as usize].parent);
            }
        }
        folders.retain(|&folder| folder != around);
        let recreated_together = |folder: u32| {
            if around == NONE {
                return false;
            }
            let (from, to) = (&arena.nodes[around as usize], &arena.nodes[folder as usize]);
            let build_output = |id: u32| RuleId::from_u8(arena.rules[id as usize]).is_build_output();
            build_output(around) && build_output(folder) && from.owner != 0 && from.owner == to.owner
        };
        let found = folders.len();
        folders.retain(|&folder| !recreated_together(folder));
        if found > 0 && folders.is_empty() {
            excused.push(link);
        }
        for folder in folders {
            let seen = stopped.entry(folder).or_default();
            if seen.len() < WITNESSES {
                seen.push(witness(arena, link));
            }
        }
    }

    arena.excused_links = excused;
    rewrite(arena, &stopped.keys().map(|&folder| (folder, RuleId::LinkedInto)).collect());
    arena.witnesses.extend(stopped);
}

/// Gives each folder in `stopped`, and everything Safe in it, the rule named for it.
fn rewrite(arena: &mut Arena, stopped: &HashMap<u32, RuleId>) {
    if stopped.is_empty() {
        return;
    }
    const UNCHANGED: u8 = u8::MAX;
    // Decided from the rules as they stand, then applied: a folder's new rule reaches only
    // what was Safe in it, through what was Safe.
    let mut changed = vec![UNCHANGED; arena.nodes.len()];
    for id in 0..arena.nodes.len() {
        if RuleId::from_u8(arena.rules[id]).verdict() != Verdict::Safe {
            continue;
        }
        let parent = arena.nodes[id].parent;
        changed[id] = match stopped.get(&(id as u32)) {
            Some(rule) => *rule as u8,
            None if parent != NONE => changed[parent as usize],
            None => UNCHANGED,
        };
    }
    for (rule, changed) in arena.rules.iter_mut().zip(changed) {
        if changed != UNCHANGED {
            *rule = changed;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::category::Category;
    use crate::fixtures::{Tree, aged, dir, file, find, judged_index, link, project, ruled};
    use crate::index::{Index, IndexBuilder, NodeId, Witness};
    use crate::rules::{RuleId, Verdict};
    use crate::zone::{Classifier, Owner, OwnerKind, Zone};

    const NOW: i64 = 1_800_000_000_000;

    fn v(i: &Index, path: &str) -> (Verdict, RuleId) {
        let rule = i.rule(find(i, path)).unwrap_or_else(|| panic!("{path} has no rule"));
        (rule.verdict(), rule)
    }

    fn safe(rule: RuleId) -> (Verdict, RuleId) {
        (Verdict::Safe, rule)
    }

    fn review(rule: RuleId) -> (Verdict, RuleId) {
        (Verdict::Review, rule)
    }

    fn keep(rule: RuleId) -> (Verdict, RuleId) {
        (Verdict::Keep, rule)
    }

    /// A folder of programs' data: each folder inside is its own program, by name.
    fn programs_root(path: &str) -> Zone {
        Zone { child_owner: true, ..ruled(path, RuleId::ProgramsRoot) }
    }

    /// `C:\` holding `code\app`, a project with full proof for its node_modules, and `other`,
    /// which a test lists itself.
    fn with_project(zones: Vec<Zone>) -> Tree {
        let mut t = Tree::new(r"C:\", zones);
        t.list(r"C:\", vec![dir("code", 0), dir("other", 0)]).list(r"C:\code", vec![dir("app", 0)]);
        project(&mut t, r"C:\code\app");
        t
    }

    #[test]
    fn default_is_review() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("stuff", 0)]).list(r"C:\stuff", vec![file("a.bin", 0, 10)]);
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\stuff\a.bin"), review(RuleId::Default));
        assert_eq!(v(&i, r"C:\stuff"), review(RuleId::Default));
        assert_eq!(v(&i, r"C:\"), review(RuleId::Default));
        assert_eq!(i.info(find(&i, r"C:\stuff\a.bin")).unwrap().verdict, Verdict::Review);
        assert_eq!(i.rule(NodeId(9_999)), None);
    }

    #[test]
    fn node_modules_in_a_project_is_safe() {
        let i = with_project(vec![]).finish(&[]);
        assert_eq!(v(&i, r"C:\code\app\node_modules"), safe(RuleId::NodeModules));
        assert_eq!(v(&i, r"C:\code\app\node_modules\x"), safe(RuleId::NodeModules));
        assert_eq!(v(&i, r"C:\code\app\node_modules\x\index.js"), safe(RuleId::NodeModules));
        assert_eq!(v(&i, r"C:\code\app"), review(RuleId::Default));
        assert_eq!(v(&i, r"C:\code\app\package.json"), review(RuleId::Default));
        assert_eq!(i.info(find(&i, r"C:\code\app\node_modules")).unwrap().verdict, Verdict::Safe);
        let root = i.project_root(find(&i, r"C:\code\app\node_modules\x\index.js"));
        assert_eq!(root, Some(find(&i, r"C:\code\app")));
        assert_eq!(i.project_root(find(&i, r"C:\code")), None);
    }

    #[test]
    fn node_modules_without_proof_is_review() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("a", 0), dir("b", 0)]);
        // no package.json beside it
        t.list(r"C:\a", vec![file("notes.txt", 0, 1), dir("node_modules", 0)]);
        t.list(r"C:\a\node_modules", vec![file("x.js", 0, 5)]);
        // a package.json, but no lockfile and no .git anywhere
        t.list(r"C:\b", vec![file("package.json", 0, 1), dir("node_modules", 0)]);
        t.list(r"C:\b\node_modules", vec![file("x.js", 0, 5)]);
        let i = t.finish(&[]);
        for path in [r"C:\a\node_modules", r"C:\a\node_modules\x.js", r"C:\b\node_modules", r"C:\b\node_modules\x.js"] {
            assert_eq!(v(&i, path), review(RuleId::Default), "{path}");
        }
    }

    #[test]
    fn a_package_inside_unproven_node_modules_proves_nothing() {
        // b has no lockfile and no git, so its node_modules is not proven. A package in it
        // that ships its own lockfile must not prove the node_modules nested in it.
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("b", 0)]);
        t.list(r"C:\b", vec![file("package.json", 0, 1), dir("node_modules", 0)]);
        t.list(r"C:\b\node_modules", vec![dir("pkg", 0)]);
        t.list(r"C:\b\node_modules\pkg", vec![file("package.json", 0, 1), file("yarn.lock", 0, 1), dir("node_modules", 0)]);
        t.list(r"C:\b\node_modules\pkg\node_modules", vec![file("dep.js", 0, 9)]);
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\b\node_modules\pkg\node_modules"), review(RuleId::Default));
        assert_eq!(v(&i, r"C:\b\node_modules"), review(RuleId::Default));
    }

    #[test]
    fn a_build_output_folder_that_is_a_project_itself_is_not_safe() {
        // bin has the .NET layout around it, but holds a project of its own: hand-written work.
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("app", 0)]);
        t.list(r"C:\app", vec![file("App.csproj", 0, 1), dir("obj", 0), dir("bin", 0)]);
        t.list(r"C:\app\bin", vec![file("package.json", 0, 1), file("cli.js", 0, 9)]);
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\app\bin"), review(RuleId::Default));
        assert_eq!(v(&i, r"C:\app\bin\cli.js"), review(RuleId::Default));
        assert_eq!(v(&i, r"C:\app\obj"), safe(RuleId::DotnetOutput));
    }

    #[test]
    fn a_known_location_with_a_project_layout_is_not_a_project() {
        // A known location is never a project, whoever owns it and whatever files it holds.
        let tools = Zone {
            owner: Some(Owner { name: "Tools".into(), kind: OwnerKind::Program, confirmed: true }),
            ..ruled(r"C:\tools", RuleId::Default)
        };
        let mut t = Tree::new(r"C:\", vec![tools]);
        t.list(r"C:\", vec![dir("tools", 0)]);
        project(&mut t, r"C:\tools");
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\tools\node_modules"), review(RuleId::Default));
        assert_eq!(v(&i, r"C:\tools\node_modules\x\index.js"), review(RuleId::Default));
    }

    #[test]
    fn a_part_of_a_repository_proves_its_node_modules() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("mono", 0)]);
        t.list(r"C:\mono", vec![dir(".git", 0), file("package.json", 0, 1), dir("packages", 0)]);
        t.list(r"C:\mono\packages", vec![dir("web", 0)]);
        t.list(r"C:\mono\packages\web", vec![file("package.json", 0, 1), dir("node_modules", 0)]);
        t.list(r"C:\mono\packages\web\node_modules", vec![file("dep.js", 0, 9)]);
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\mono\packages\web\node_modules"), safe(RuleId::NodeModules));
        assert_eq!(v(&i, r"C:\mono\packages\web\node_modules\dep.js"), safe(RuleId::NodeModules));
        assert_eq!(v(&i, r"C:\mono\packages\web"), review(RuleId::Default));
    }

    #[test]
    fn every_build_output_rule_has_a_pass_and_a_near_miss() {
        use crate::winfs::RawEntry;
        let f = |name: &str| file(name, 0, 1);
        let d = |name: &str| dir(name, 0);
        // (the folder, what is beside it, what is inside it, the rule or none)
        let cases: Vec<(&str, Vec<RawEntry>, Vec<RawEntry>, Option<RuleId>)> = vec![
            ("target", vec![f("Cargo.toml")], vec![f(".rustc_info.json"), d("debug")], Some(RuleId::CargoTarget)),
            ("target", vec![f("Cargo.toml")], vec![f("notes.txt")], None),
            (".next", vec![f("package.json"), f("package-lock.json")], vec![f("BUILD_ID")], Some(RuleId::NextBuild)),
            (".next", vec![f("package.json")], vec![f("BUILD_ID")], None),
            (".turbo", vec![f("turbo.json"), d(".git")], vec![f("a.log")], Some(RuleId::TurboCache)),
            (".turbo", vec![f("turbo.json"), f("readme.md")], vec![f("a.log")], None),
            ("obj", vec![f("App.csproj")], vec![f("project.assets.json")], Some(RuleId::DotnetOutput)),
            ("obj", vec![f("App.sln")], vec![f("project.assets.json")], None),
            ("bin", vec![f("App.csproj"), d("obj")], vec![f("App.dll")], Some(RuleId::DotnetOutput)),
            ("bin", vec![f("App.csproj")], vec![f("App.dll")], None),
            ("__pycache__", vec![f("pyproject.toml")], vec![f("m.cpython-312.pyc")], Some(RuleId::PyCache)),
            ("__pycache__", vec![f("pyproject.toml")], vec![f("m.pyc"), f("notes.txt")], None),
            // proof, but no project Memoger found around it
            ("__pycache__", vec![f("readme.md")], vec![f("m.pyc")], None),
        ];
        for (n, (name, mut beside, inside, rule)) in cases.into_iter().enumerate() {
            let mut t = Tree::new(r"C:\", vec![]);
            t.list(r"C:\", vec![dir("p", 0)]);
            beside.push(dir(name, 0));
            t.list(r"C:\p", beside);
            let first_inside = inside[0].name.to_string_lossy().into_owned();
            t.list(&format!(r"C:\p\{name}"), inside);
            let i = t.finish(&[]);
            let expected = rule.map_or(review(RuleId::Default), safe);
            assert_eq!(v(&i, &format!(r"C:\p\{name}")), expected, "case {n}: {name}");
            assert_eq!(v(&i, &format!(r"C:\p\{name}\{first_inside}")), expected, "case {n}: inside {name}");
        }
    }

    #[test]
    fn an_installed_program_with_a_project_layout_stays_keep() {
        let mut t = Tree::new(r"C:\", vec![ruled(r"C:\Program Files\Foo", RuleId::InstalledProgram)]);
        t.list(r"C:\", vec![dir("Program Files", 0)]).list(r"C:\Program Files", vec![dir("Foo", 0)]);
        t.list(r"C:\Program Files\Foo", vec![dir("resources", 0)]).list(r"C:\Program Files\Foo\resources", vec![dir("app", 0)]);
        t.list(
            r"C:\Program Files\Foo\resources\app",
            vec![file("package.json", 0, 1), file("package-lock.json", 0, 1), dir("node_modules", 0)],
        );
        t.list(r"C:\Program Files\Foo\resources\app\node_modules", vec![file("x.js", 0, 5)]);
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\Program Files\Foo\resources\app\node_modules"), keep(RuleId::InstalledProgram));
        assert_eq!(v(&i, r"C:\Program Files\Foo\resources\app\node_modules\x.js"), keep(RuleId::InstalledProgram));
        assert_eq!(v(&i, r"C:\Program Files\Foo"), keep(RuleId::InstalledProgram));
    }

    /// `C:\L` is a folder of programs' data holding `name\app`, a project with full proof.
    fn program_data_with_a_project(name: &str, classifier: Classifier) -> Index {
        let mut t = Tree::with_classifier(r"C:\", classifier);
        t.list(r"C:\", vec![dir("L", 0)]).list(r"C:\L", vec![dir(name, 0)]);
        t.list(&format!(r"C:\L\{name}"), vec![file("data.vhdx", 0, 50), dir("app", 0)]);
        project(&mut t, &format!(r"C:\L\{name}\app"));
        t.finish(&[])
    }

    #[test]
    fn an_unclaimed_program_folder_with_a_project_layout_is_not_safe() {
        let i = program_data_with_a_project("Foo", Classifier::new(vec![programs_root(r"C:\L")]));
        assert_eq!(v(&i, r"C:\L\Foo\app\node_modules"), review(RuleId::Leftover));
        assert_eq!(v(&i, r"C:\L\Foo\app\node_modules\x\index.js"), review(RuleId::Leftover));
        assert_eq!(v(&i, r"C:\L\Foo"), review(RuleId::Leftover));
        assert_eq!(v(&i, r"C:\L"), keep(RuleId::ProgramsRoot));
        assert_eq!(i.claimed_by(find(&i, r"C:\L\Foo")), None);
    }

    #[test]
    fn a_claimed_program_folder_is_keep() {
        let classifier = Classifier::new(vec![programs_root(r"C:\L")])
            .with_claims(vec![("Docker Desktop".into(), "Docker Desktop".into())]);
        let i = program_data_with_a_project("Docker", classifier);
        assert_eq!(v(&i, r"C:\L\Docker\data.vhdx"), keep(RuleId::ProgramData));
        assert_eq!(v(&i, r"C:\L\Docker"), keep(RuleId::ProgramData));
        assert_eq!(v(&i, r"C:\L\Docker\app\node_modules"), keep(RuleId::ProgramData));
        assert_eq!(i.claimed_by(find(&i, r"C:\L\Docker\data.vhdx")), Some("Docker Desktop"));
        assert_eq!(i.claimed_by(find(&i, r"C:\L")), None);
    }

    #[test]
    fn a_known_cache_is_safe_inside_a_keep_profile() {
        let mut t = Tree::new(
            r"C:\",
            vec![
                ruled(r"C:\L\Chrome\User Data", RuleId::BrowserProfile),
                ruled(r"C:\L\Chrome\User Data\*\Cache", RuleId::BrowserCache),
            ],
        );
        t.list(r"C:\", vec![dir("L", 0)]).list(r"C:\L", vec![dir("Chrome", 0)]);
        t.list(r"C:\L\Chrome", vec![dir("User Data", 0)]).list(r"C:\L\Chrome\User Data", vec![dir("Default", 0)]);
        t.list(r"C:\L\Chrome\User Data\Default", vec![file("Bookmarks", 0, 3), dir("Cache", 0)]);
        t.list(r"C:\L\Chrome\User Data\Default\Cache", vec![file("f", 0, 40)]);
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\L\Chrome\User Data\Default\Cache"), safe(RuleId::BrowserCache));
        assert_eq!(v(&i, r"C:\L\Chrome\User Data\Default\Cache\f"), safe(RuleId::BrowserCache));
        assert_eq!(v(&i, r"C:\L\Chrome\User Data\Default\Bookmarks"), keep(RuleId::BrowserProfile));
        assert_eq!(v(&i, r"C:\L\Chrome\User Data\Default"), keep(RuleId::BrowserProfile));
    }

    #[test]
    fn a_package_cache_is_safe_and_the_tool_around_it_is_keep() {
        let mut t = Tree::new(
            r"C:\",
            vec![ruled(r"C:\Users\b\.cargo", RuleId::ToolHome), ruled(r"C:\Users\b\.cargo\registry", RuleId::PackageCache)],
        );
        t.list(r"C:\", vec![dir("Users", 0)]).list(r"C:\Users", vec![dir("b", 0)]).list(r"C:\Users\b", vec![dir(".cargo", 0)]);
        t.list(r"C:\Users\b\.cargo", vec![dir("bin", 0), dir("registry", 0), file("config.toml", 0, 1)]);
        t.list(r"C:\Users\b\.cargo\bin", vec![file("cargo.exe", 0, 30)]);
        t.list(r"C:\Users\b\.cargo\registry", vec![dir("cache", 0)]);
        t.list(r"C:\Users\b\.cargo\registry\cache", vec![file("serde.crate", 0, 20)]);
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\Users\b\.cargo\registry"), safe(RuleId::PackageCache));
        assert_eq!(v(&i, r"C:\Users\b\.cargo\registry\cache\serde.crate"), safe(RuleId::PackageCache));
        assert_eq!(v(&i, r"C:\Users\b\.cargo"), keep(RuleId::ToolHome));
        assert_eq!(v(&i, r"C:\Users\b\.cargo\bin\cargo.exe"), keep(RuleId::ToolHome));
        assert_eq!(v(&i, r"C:\Users\b\.cargo\config.toml"), keep(RuleId::ToolHome));
    }

    #[test]
    fn known_safe_locations_are_safe_and_their_neighbours_are_not() {
        let mut t = Tree::new(
            r"C:\",
            vec![
                programs_root(r"C:\L"),
                ruled(r"C:\L\CrashDumps", RuleId::CrashDumps),
                ruled(r"C:\L\Yarn", RuleId::ToolHome),
                ruled(r"C:\L\Yarn\Cache", RuleId::Unverified),
            ],
        );
        t.list(r"C:\", vec![dir("L", 0)]).list(r"C:\L", vec![dir("CrashDumps", 0), dir("CrashDumpsOld", 0), dir("Yarn", 0)]);
        t.list(r"C:\L\CrashDumps", vec![file("a.dmp", 0, 9)]).list(r"C:\L\CrashDumpsOld", vec![file("a.dmp", 0, 9)]);
        t.list(r"C:\L\Yarn", vec![dir("Cache", 0)]).list(r"C:\L\Yarn\Cache", vec![file("x", 0, 9)]);
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\L\CrashDumps\a.dmp"), safe(RuleId::CrashDumps));
        assert_eq!(v(&i, r"C:\L\CrashDumpsOld\a.dmp"), review(RuleId::Leftover));
        assert_eq!(v(&i, r"C:\L\Yarn\Cache\x"), review(RuleId::Unverified));
        assert_eq!(v(&i, r"C:\L\Yarn\Cache"), review(RuleId::Unverified));
        assert_eq!(v(&i, r"C:\L\Yarn"), keep(RuleId::ToolHome));
    }

    fn tagged_folders() -> Index {
        let mut t = Tree::new(
            r"C:\",
            vec![ruled(r"C:\Program Files\Foo", RuleId::InstalledProgram), ruled(r"C:\z", RuleId::Default)],
        );
        t.list(r"C:\", vec![dir("x", 0), dir("Program Files", 0), dir("z", 0), file("CACHEDIR.TAG", 0, 43)]);
        t.list(r"C:\x", vec![dir("cache", 0), dir("proj", 0)]);
        t.list(r"C:\x\cache", vec![file("CACHEDIR.TAG", 0, 43), dir("blobs", 0)]).list(r"C:\x\cache\blobs", vec![file("b", 0, 70)]);
        t.list(r"C:\x\proj", vec![file("CACHEDIR.TAG", 0, 43), file("package.json", 0, 1)]);
        t.list(r"C:\Program Files", vec![dir("Foo", 0)]).list(r"C:\Program Files\Foo", vec![dir("cache", 0)]);
        t.list(r"C:\Program Files\Foo\cache", vec![file("CACHEDIR.TAG", 0, 43)]);
        t.list(r"C:\z", vec![file("CACHEDIR.TAG", 0, 43)]);
        for tagged in [r"C:\", r"C:\x\cache", r"C:\x\proj", r"C:\Program Files\Foo\cache", r"C:\z"] {
            t.tag(tagged);
        }
        t.finish(&[])
    }

    #[test]
    fn a_cache_tag_makes_a_folder_safe_where_nothing_forbids_it() {
        let i = tagged_folders();
        assert_eq!(v(&i, r"C:\x\cache"), safe(RuleId::CacheDirTag));
        assert_eq!(v(&i, r"C:\x\cache\blobs\b"), safe(RuleId::CacheDirTag));
        assert_eq!(v(&i, r"C:\Program Files\Foo\cache"), keep(RuleId::InstalledProgram));
        assert_eq!(v(&i, r"C:\z"), review(RuleId::Default)); // a known location is never a cache by its tag
        assert_eq!(v(&i, r"C:\x\proj"), review(RuleId::Default)); // it holds a project file
        assert_eq!(v(&i, r"C:\"), review(RuleId::Default)); // a drive is never a cache
        assert_eq!(v(&i, r"C:\x"), review(RuleId::Default));
    }

    #[test]
    fn a_cache_tag_does_not_make_an_unclaimed_program_folder_safe() {
        // The tag names a cache, but whose, and what else is in there, nobody can say.
        let mut t = Tree::with_classifier(r"C:\", Classifier::new(vec![programs_root(r"C:\L")]));
        t.list(r"C:\", vec![dir("L", 0)]).list(r"C:\L", vec![dir("Foo", 0)]);
        t.list(r"C:\L\Foo", vec![file("CACHEDIR.TAG", 0, 43), file("licence.key", 0, 5)]);
        t.tag(r"C:\L\Foo");
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\L\Foo"), review(RuleId::Leftover));
        assert_eq!(v(&i, r"C:\L\Foo\licence.key"), review(RuleId::Leftover));
    }

    #[test]
    fn a_tagged_python_environment_is_not_safe() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("code", 0)]).list(r"C:\code", vec![dir("app", 0)]);
        t.list(r"C:\code\app", vec![file("pyproject.toml", 0, 1), dir(".venv", 0)]);
        t.list(r"C:\code\app\.venv", vec![file("pyvenv.cfg", 0, 1), file("CACHEDIR.TAG", 0, 43), dir("Lib", 0)]);
        t.list(r"C:\code\app\.venv\Lib", vec![file("site.py", 0, 9)]);
        t.tag(r"C:\code\app\.venv");
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\code\app\.venv"), review(RuleId::Default));
        assert_eq!(v(&i, r"C:\code\app\.venv\Lib\site.py"), review(RuleId::Default));
    }

    #[test]
    fn a_cargo_target_is_named_as_such_not_as_a_tagged_cache() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("r", 0)]).list(r"C:\r", vec![file("Cargo.toml", 0, 1), dir("target", 0)]);
        t.list(r"C:\r\target", vec![file("CACHEDIR.TAG", 0, 43), dir("debug", 0)]).list(r"C:\r\target\debug", vec![file("r.exe", 0, 90)]);
        t.tag(r"C:\r\target");
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\r\target"), safe(RuleId::CargoTarget));
        assert_eq!(v(&i, r"C:\r\target\debug\r.exe"), safe(RuleId::CargoTarget));
    }

    fn cloud_folder() -> Index {
        let mut t = Tree::new(r"C:\", vec![ruled(r"C:\Users\b\OneDrive", RuleId::CloudSynced)]);
        t.list(r"C:\", vec![dir("Users", 0)]).list(r"C:\Users", vec![dir("b", 0)]).list(r"C:\Users\b", vec![dir("OneDrive", 0)]);
        t.list(r"C:\Users\b\OneDrive", vec![dir("app", 0), dir("cache", 0), file("cv.docx", 0, 5)]);
        project(&mut t, r"C:\Users\b\OneDrive\app");
        t.list(r"C:\Users\b\OneDrive\cache", vec![file("CACHEDIR.TAG", 0, 43)]);
        t.tag(r"C:\Users\b\OneDrive\cache");
        t.finish(&[])
    }

    #[test]
    fn nothing_in_a_cloud_folder_is_safe() {
        let i = cloud_folder();
        for path in [
            r"C:\Users\b\OneDrive\app\node_modules",
            r"C:\Users\b\OneDrive\app\node_modules\x\index.js",
            r"C:\Users\b\OneDrive\cache",
            r"C:\Users\b\OneDrive\cv.docx",
            r"C:\Users\b\OneDrive",
        ] {
            assert_eq!(v(&i, path), review(RuleId::CloudSynced), "{path}");
        }
    }

    #[test]
    fn your_folders_are_review_and_a_project_in_them_keeps_its_build_output() {
        let mut t = Tree::new(r"C:\", vec![ruled(r"C:\Users\b\Downloads", RuleId::YourFiles)]);
        t.list(r"C:\", vec![dir("Users", 0)]).list(r"C:\Users", vec![dir("b", 0)]).list(r"C:\Users\b", vec![dir("Downloads", 0)]);
        t.list(r"C:\Users\b\Downloads", vec![file("clip.mp4", 0, 500), dir("app", 0)]);
        project(&mut t, r"C:\Users\b\Downloads\app");
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\Users\b\Downloads\clip.mp4"), review(RuleId::YourFiles));
        assert_eq!(v(&i, r"C:\Users\b\Downloads"), review(RuleId::YourFiles));
        assert_eq!(v(&i, r"C:\Users\b\Downloads\app\package.json"), review(RuleId::YourFiles));
        assert_eq!(v(&i, r"C:\Users\b\Downloads\app\node_modules"), safe(RuleId::NodeModules));
    }

    fn temp_folder(now: i64) -> Index {
        let old = |e| aged(e, now, 8, 8);
        let mut t = Tree::new(r"C:\", vec![ruled(r"C:\L\Temp", RuleId::Temp)]);
        t.list(r"C:\", vec![dir("L", 0)]).list(r"C:\L", vec![old(dir("Temp", 0))]);
        t.list(
            r"C:\L\Temp",
            vec![
                old(file("old.tmp", 0, 10)),
                aged(file("new.tmp", 0, 10), now, 1, 1),
                aged(file("copied.tmp", 0, 10), now, 30, 0),
                file("undated.tmp", 0, 10),
                old(dir("dir", 0)),
                old(dir("olddir", 0)),
                old(dir("locked", 0)),
                old(link("j", r"D:\elsewhere")),
            ],
        );
        t.list(r"C:\L\Temp\dir", vec![old(file("sibling.tmp", 0, 5)), old(dir("deep", 0))]);
        t.list(r"C:\L\Temp\dir\deep", vec![aged(file("fresh.tmp", 0, 5), now, 0, 0)]);
        t.list(r"C:\L\Temp\olddir", vec![old(file("a.tmp", 0, 5)), old(dir("sub", 0)), old(link("k", r"D:\elsewhere"))]);
        t.list(r"C:\L\Temp\olddir\sub", vec![old(file("b.tmp", 0, 5))]);
        let locked = t.dir_id(r"C:\L\Temp\locked");
        t.builder.mark_unreadable(locked);
        t.finish_at(&[], now)
    }

    #[test]
    fn temp_files_untouched_for_seven_days_are_safe() {
        let i = temp_folder(NOW);
        assert_eq!(v(&i, r"C:\L\Temp\old.tmp"), safe(RuleId::TempOld));
        assert_eq!(v(&i, r"C:\L\Temp\new.tmp"), review(RuleId::Temp));
        assert_eq!(v(&i, r"C:\L\Temp\copied.tmp"), review(RuleId::Temp));
        assert_eq!(v(&i, r"C:\L\Temp\undated.tmp"), review(RuleId::Temp)); // a missing date is never "old"
        assert_eq!(v(&i, r"C:\L\Temp\dir"), review(RuleId::Temp));
        assert_eq!(v(&i, r"C:\L\Temp\dir\deep"), review(RuleId::Temp));
        assert_eq!(v(&i, r"C:\L\Temp\dir\sibling.tmp"), review(RuleId::Temp)); // old, but beside something in use
        assert_eq!(v(&i, r"C:\L\Temp\olddir"), safe(RuleId::TempOld));
        assert_eq!(v(&i, r"C:\L\Temp\olddir\sub\b.tmp"), safe(RuleId::TempOld));
        assert_eq!(v(&i, r"C:\L\Temp\olddir\k"), safe(RuleId::TempOld)); // a link goes with its folder
        assert_eq!(v(&i, r"C:\L\Temp\j"), review(RuleId::Link));
        assert_eq!(v(&i, r"C:\L\Temp\locked"), review(RuleId::Unread));
        assert_eq!(v(&i, r"C:\L\Temp"), review(RuleId::Temp)); // the Temp folder itself is never removed
    }

    fn unreadable_folders() -> Index {
        let mut t = Tree::new(r"C:\", vec![ruled(r"C:\Windows", RuleId::System)]);
        t.list(r"C:\", vec![dir("code", 0), dir("secret", 0), dir("Windows", 0)]).list(r"C:\code", vec![dir("app", 0)]);
        t.list(r"C:\code\app", vec![file("package.json", 0, 1), file("pnpm-lock.yaml", 0, 1), dir("node_modules", 0)]);
        t.list(r"C:\code\app\node_modules", vec![dir("x", 0), dir("locked", 0), link("j", r"D:\elsewhere")]);
        t.list(r"C:\code\app\node_modules\x", vec![file("index.js", 0, 100)]);
        t.list(r"C:\Windows", vec![dir("CSC", 0)]);
        for path in [r"C:\secret", r"C:\code\app\node_modules\locked", r"C:\Windows\CSC"] {
            let id = t.dir_id(path);
            t.builder.mark_unreadable(id);
        }
        t.finish(&[])
    }

    #[test]
    fn an_unreadable_folder_is_never_judged() {
        let i = unreadable_folders();
        assert_eq!(v(&i, r"C:\secret"), review(RuleId::Unread));
        // one inside node_modules: nothing can vouch for the whole of it
        assert_eq!(v(&i, r"C:\code\app\node_modules"), review(RuleId::Unread));
        assert_eq!(v(&i, r"C:\code\app\node_modules\x\index.js"), review(RuleId::Unread));
        assert_eq!(v(&i, r"C:\code\app\node_modules\j"), review(RuleId::Unread));
        assert_eq!(v(&i, r"C:\code\app\node_modules\locked"), review(RuleId::Unread));
        assert_eq!(
            i.witnesses(find(&i, r"C:\code\app\node_modules\x")),
            [Witness { path: r"C:\code\app\node_modules\locked".into(), target: None }]
        );
        assert_eq!(v(&i, r"C:\Windows\CSC"), keep(RuleId::System));
        assert!(i.witnesses(find(&i, r"C:\secret")).is_empty());
    }

    fn unsafe_inside(inner: RuleId) -> Index {
        let mut t = Tree::new(r"C:\", vec![ruled(r"C:\code\app\bin\tool", inner)]);
        t.list(r"C:\", vec![dir("code", 0)]).list(r"C:\code", vec![dir("app", 0)]);
        t.list(r"C:\code\app", vec![file("App.csproj", 0, 1), dir("obj", 0), dir("bin", 0)]);
        t.list(r"C:\code\app\obj", vec![file("a.cache", 0, 5)]);
        t.list(r"C:\code\app\bin", vec![file("App.dll", 0, 20), dir("tool", 0), dir("Debug", 0)]);
        t.list(r"C:\code\app\bin\tool", vec![file("tool.exe", 0, 30)]);
        t.list(r"C:\code\app\bin\Debug", vec![file("App.pdb", 0, 7)]);
        t.finish(&[])
    }

    #[test]
    fn something_unsafe_inside_stops_a_safe_folder() {
        let i = unsafe_inside(RuleId::InstalledProgram);
        assert_eq!(v(&i, r"C:\code\app\bin"), review(RuleId::HoldsUnsafe));
        assert_eq!(v(&i, r"C:\code\app\bin\App.dll"), review(RuleId::HoldsUnsafe));
        assert_eq!(v(&i, r"C:\code\app\bin\Debug\App.pdb"), review(RuleId::HoldsUnsafe));
        assert_eq!(v(&i, r"C:\code\app\bin\tool"), keep(RuleId::InstalledProgram));
        assert_eq!(v(&i, r"C:\code\app\bin\tool\tool.exe"), keep(RuleId::InstalledProgram));
        assert_eq!(v(&i, r"C:\code\app\obj"), safe(RuleId::DotnetOutput)); // its neighbour is untouched
        let witness = [Witness { path: r"C:\code\app\bin\tool".into(), target: None }];
        assert_eq!(i.witnesses(find(&i, r"C:\code\app\bin")), witness);
        assert_eq!(i.witnesses(find(&i, r"C:\code\app\bin\Debug\App.pdb")), witness);
        assert!(i.witnesses(find(&i, r"C:\code\app\bin\tool")).is_empty(), "the kept thing itself lost nothing");
        assert!(i.witnesses(find(&i, r"C:\code\app\obj")).is_empty());

        let i = unsafe_inside(RuleId::Unverified);
        assert_eq!(v(&i, r"C:\code\app\bin"), review(RuleId::HoldsUnsafe));
        assert_eq!(v(&i, r"C:\code\app\bin\tool"), review(RuleId::Unverified));
    }

    #[test]
    fn a_folder_remembers_at_most_five_witnesses() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("app", 0)]);
        t.list(r"C:\app", vec![file("package.json", 0, 1), file("yarn.lock", 0, 1), dir("node_modules", 0)]);
        let locked: Vec<String> = (0..8).map(|n| format!("locked{n}")).collect();
        t.list(r"C:\app\node_modules", locked.iter().map(|n| dir(n, 0)).collect());
        for name in &locked {
            let id = t.dir_id(&format!(r"C:\app\node_modules\{name}"));
            t.builder.mark_unreadable(id);
        }
        let i = t.finish(&[]);
        assert_eq!(i.witnesses(find(&i, r"C:\app\node_modules")).len(), 5);
    }

    #[test]
    fn everything_inside_a_safe_folder_is_safe() {
        let fixtures = [
            with_project(vec![]).finish(&[]),
            tagged_folders(),
            cloud_folder(),
            temp_folder(NOW),
            unreadable_folders(),
            unsafe_inside(RuleId::InstalledProgram),
            unsafe_inside(RuleId::Unverified),
            links(),
            judged_index(NOW),
            linked_from_elsewhere(r"C:\code\app\node_modules\x"),
            workspace().finish(&[]),
        ];
        for (n, i) in fixtures.iter().enumerate() {
            for id in (0..i.len() as u32).map(NodeId) {
                let info = i.info(id).unwrap();
                let Some(parent) = info.parent else { continue };
                if i.info(parent).unwrap().verdict == Verdict::Safe {
                    assert_eq!(info.verdict, Verdict::Safe, "fixture {n}: {:?} is not safe inside a safe folder", i.path(id));
                }
            }
        }
    }

    fn links() -> Index {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("code", 0), link("j", r"D:\elsewhere")]).list(r"C:\code", vec![dir("app", 0)]);
        t.list(r"C:\code\app", vec![file("package.json", 0, 1), file("pnpm-lock.yaml", 0, 1), dir("node_modules", 0)]);
        t.list(r"C:\code\app\node_modules", vec![link("dep", r"C:\code\app\node_modules\.pnpm\dep"), dir(".pnpm", 0)]);
        t.list(r"C:\code\app\node_modules\.pnpm", vec![dir("dep", 0)]);
        t.finish(&[])
    }

    #[test]
    fn a_link_alone_is_review_and_goes_with_a_safe_folder() {
        let i = links();
        assert_eq!(v(&i, r"C:\j"), review(RuleId::Link));
        assert_eq!(v(&i, r"C:\code\app\node_modules\dep"), safe(RuleId::NodeModules));
    }

    #[test]
    fn a_link_inside_a_kept_folder_is_kept() {
        let mut t = Tree::new(r"C:\", vec![ruled(r"C:\Windows", RuleId::System)]);
        t.list(r"C:\", vec![dir("Windows", 0)]).list(r"C:\Windows", vec![link("j", r"C:\Windows\System32")]);
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\Windows\j"), keep(RuleId::System));
    }

    #[test]
    fn files_windows_keeps_at_the_drive_root_are_keep() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![file("pagefile.sys", 0, 900), file("notes.txt", 0, 1), dir("d", 0)]);
        t.list(r"C:\d", vec![file("pagefile.sys", 0, 5)]);
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\pagefile.sys"), keep(RuleId::System));
        assert_eq!(v(&i, r"C:\notes.txt"), review(RuleId::Default));
        assert_eq!(v(&i, r"C:\d\pagefile.sys"), review(RuleId::Default)); // only at the root of a drive
    }

    #[test]
    fn the_holding_area_is_keep() {
        let holding = Zone {
            path: r"*\Memoger Holding".into(),
            category: Some(Category::Holding),
            owner: Some(Owner { name: "Memoger".into(), kind: OwnerKind::Memoger, confirmed: true }),
            child_owner: false,
            tool_homes: false,
            rule: RuleId::HoldingArea,
        };
        let mut t = Tree::new(r"D:\", vec![holding]);
        t.list(r"D:\", vec![dir("Memoger Holding", 0)]);
        t.list(r"D:\Memoger Holding", vec![file("journal.jsonl", 0, 2), dir("000001", 0)]);
        t.list(r"D:\Memoger Holding\000001", vec![dir("node_modules", 0), file("package.json", 0, 1), file("yarn.lock", 0, 1)]);
        t.list(r"D:\Memoger Holding\000001\node_modules", vec![file("x.js", 0, 100)]);
        let i = t.finish(&[]);
        for path in [
            r"D:\Memoger Holding",
            r"D:\Memoger Holding\journal.jsonl",
            r"D:\Memoger Holding\000001\node_modules",
            r"D:\Memoger Holding\000001\node_modules\x.js",
        ] {
            assert_eq!(v(&i, path), keep(RuleId::HoldingArea), "{path}");
            assert_eq!(i.info(find(&i, path)).unwrap().category, Category::Holding, "{path}");
        }
        assert_eq!(i.totals().category_bytes[Category::Holding.index()], 104);
    }

    #[test]
    fn a_folder_scanned_alone_keeps_its_verdict() {
        let whole = with_project(vec![]).finish(&[]);
        let above = whole.inherited(find(&whole, r"C:\code\app\node_modules\x")).unwrap();
        let mut alone = Tree::inheriting(r"C:\code\app\node_modules\x", Classifier::new(vec![]), above);
        alone.list(r"C:\code\app\node_modules\x", vec![file("index.js", 0, 100), dir("lib", 0)]);
        alone.list(r"C:\code\app\node_modules\x\lib", vec![file("a.js", 0, 4)]);
        let i = alone.finish(&[]);
        assert_eq!(v(&i, r"C:\code\app\node_modules\x"), safe(RuleId::NodeModules));
        assert_eq!(v(&i, r"C:\code\app\node_modules\x\index.js"), safe(RuleId::NodeModules));
        assert_eq!(v(&i, r"C:\code\app\node_modules\x\lib\a.js"), safe(RuleId::NodeModules));
    }

    #[test]
    fn a_temp_folder_scanned_alone_is_judged_again_from_the_dates() {
        let whole = temp_folder(NOW);
        assert_eq!(v(&whole, r"C:\L\Temp\olddir"), safe(RuleId::TempOld));
        let above = whole.inherited(find(&whole, r"C:\L\Temp\olddir")).unwrap();
        let mut alone = Tree::inheriting(r"C:\L\Temp\olddir", Classifier::new(vec![]), above.clone());
        alone.list(r"C:\L\Temp\olddir", vec![aged(file("a.tmp", 0, 5), NOW, 8, 8), aged(file("today.tmp", 0, 5), NOW, 0, 0)]);
        let i = alone.finish_at(&[], NOW);
        assert_eq!(v(&i, r"C:\L\Temp\olddir"), review(RuleId::Temp));
        assert_eq!(v(&i, r"C:\L\Temp\olddir\today.tmp"), review(RuleId::Temp));
        assert_eq!(v(&i, r"C:\L\Temp\olddir\a.tmp"), review(RuleId::Temp));

        // Still old: the folder's own dates came along from the earlier scan.
        let mut alone = Tree::inheriting(r"C:\L\Temp\olddir", Classifier::new(vec![]), above);
        alone.list(r"C:\L\Temp\olddir", vec![aged(file("a.tmp", 0, 5), NOW, 8, 8)]);
        let i = alone.finish_at(&[], NOW);
        assert_eq!(v(&i, r"C:\L\Temp\olddir"), safe(RuleId::TempOld));

        // The Temp folder itself, scanned alone, is still the Temp folder.
        let above = whole.inherited(find(&whole, r"C:\L\Temp")).unwrap();
        let mut alone = Tree::inheriting(r"C:\L\Temp", Classifier::new(vec![]), above);
        alone.list(r"C:\L\Temp", vec![aged(file("old.tmp", 0, 10), NOW, 8, 8)]);
        let i = alone.finish_at(&[], NOW);
        assert_eq!(v(&i, r"C:\L\Temp"), review(RuleId::Temp));
        assert_eq!(v(&i, r"C:\L\Temp\old.tmp"), safe(RuleId::TempOld));
    }

    /// Two things in Temp, each a folder of folders: one with a file someone still writes to
    /// next to a program folder that never changes, and one nobody has touched.
    fn temp_things() -> Index {
        let old = |e| aged(e, NOW, 30, 30);
        let mut t = Tree::new(r"C:\", vec![ruled(r"C:\Temp", RuleId::Temp)]);
        t.list(r"C:\", vec![old(dir("Temp", 0))]);
        t.list(r"C:\Temp", vec![old(dir("live", 0)), old(dir("done", 0)), old(file("loose.tmp", 0, 5))]);
        for name in ["live", "done"] {
            let at = format!(r"C:\Temp\{name}");
            t.list(&at, vec![old(dir("bin", 0)), old(dir("data", 0))]);
            t.list(&format!(r"{at}\bin"), vec![old(dir("x64", 0))]);
            t.list(&format!(r"{at}\bin\x64"), vec![old(file("app.dll", 0, 900))]);
            t.list(&format!(r"{at}\data"), vec![aged(file("state.db", 0, 5), NOW, 30, if name == "live" { 1 } else { 30 })]);
        }
        t.finish_at(&[], NOW)
    }

    #[test]
    fn an_old_part_of_something_in_use_is_not_an_old_temporary_file() {
        let i = temp_things();
        for part in ["", r"\bin", r"\bin\x64", r"\bin\x64\app.dll", r"\data", r"\data\state.db"] {
            assert_eq!(v(&i, &format!(r"C:\Temp\live{part}")), review(RuleId::Temp), "live{part}");
            assert_eq!(v(&i, &format!(r"C:\Temp\done{part}")), safe(RuleId::TempOld), "done{part}");
        }
        assert_eq!(v(&i, r"C:\Temp\loose.tmp"), safe(RuleId::TempOld)); // the Temp folder is not one thing
    }

    #[test]
    fn an_old_part_of_something_in_use_does_not_turn_safe_when_scanned_alone() {
        let whole = temp_things();
        for (name, expected) in [("live", review(RuleId::Temp)), ("done", safe(RuleId::TempOld))] {
            let at = format!(r"C:\Temp\{name}\bin");
            let above = whole.inherited(find(&whole, &at)).unwrap();
            let mut alone = Tree::inheriting(&at, Classifier::new(vec![]), above);
            alone.list(&at, vec![aged(dir("x64", 0), NOW, 30, 30)]);
            alone.list(&format!(r"{at}\x64"), vec![aged(file("app.dll", 0, 900), NOW, 30, 30)]);
            let i = alone.finish_at(&[], NOW);
            assert_eq!(v(&i, &at), expected);
            assert_eq!(v(&i, &format!(r"{at}\x64\app.dll")), expected);
        }
    }

    #[test]
    fn a_review_folder_scanned_alone_does_not_turn_safe() {
        let whole = judged_index(NOW);
        let above = whole.inherited(find(&whole, r"C:\media")).unwrap();
        let mut alone = Tree::inheriting(r"C:\media", Classifier::new(vec![]), above);
        alone.list(r"C:\media", vec![file("clip.mp4", 0, 500)]);
        let i = alone.finish(&[]);
        assert_eq!(v(&i, r"C:\media"), review(RuleId::Default));
        assert_eq!(v(&i, r"C:\media\clip.mp4"), review(RuleId::Default));

        // A project folder scanned alone still proves its node_modules from its own listing.
        let above = whole.inherited(find(&whole, r"C:\code\app")).unwrap();
        let mut alone = Tree::inheriting(r"C:\code\app", Classifier::new(vec![]), above);
        project(&mut alone, r"C:\code\app");
        let i = alone.finish(&[]);
        assert_eq!(v(&i, r"C:\code\app"), review(RuleId::Default));
        assert_eq!(v(&i, r"C:\code\app\node_modules"), safe(RuleId::NodeModules));

        // A kept folder scanned alone is still kept, and so is what a claim made Keep.
        let above = whole.inherited(find(&whole, r"C:\Windows")).unwrap();
        let mut alone = Tree::inheriting(r"C:\Windows", Classifier::new(vec![]), above);
        alone.list(r"C:\Windows", vec![file("notepad.exe", 0, 50)]);
        assert_eq!(v(&alone.finish(&[]), r"C:\Windows\notepad.exe"), keep(RuleId::System));
    }

    #[test]
    fn a_claim_survives_a_scan_of_the_folder_alone() {
        let classifier = Classifier::new(vec![programs_root(r"C:\L")])
            .with_claims(vec![("Docker Desktop".into(), "Docker Desktop".into())]);
        let whole = program_data_with_a_project("Docker", classifier);
        let above = whole.inherited(find(&whole, r"C:\L\Docker")).unwrap();
        let mut alone = Tree::inheriting(r"C:\L\Docker", Classifier::new(vec![]), above);
        alone.list(r"C:\L\Docker", vec![file("data.vhdx", 0, 50)]);
        let i = alone.finish(&[]);
        assert_eq!(v(&i, r"C:\L\Docker\data.vhdx"), keep(RuleId::ProgramData));
        assert_eq!(i.claimed_by(find(&i, r"C:\L\Docker\data.vhdx")), Some("Docker Desktop"));
    }

    #[test]
    fn a_scan_that_starts_below_a_known_location_still_knows_it() {
        let zones = vec![programs_root(r"C:\L"), ruled(r"C:\L\CrashDumps", RuleId::CrashDumps)];
        let mut t = Tree::new(r"C:\L\Foo\data", zones.clone());
        t.list(r"C:\L\Foo\data", vec![file("a.db", 0, 9)]);
        assert_eq!(v(&t.finish(&[]), r"C:\L\Foo\data\a.db"), review(RuleId::Leftover));
        let mut t = Tree::new(r"C:\L\CrashDumps", zones);
        t.list(r"C:\L\CrashDumps", vec![file("a.dmp", 0, 9)]);
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\L\CrashDumps"), safe(RuleId::CrashDumps));
        assert_eq!(v(&i, r"C:\L\CrashDumps\a.dmp"), safe(RuleId::CrashDumps));
    }

    #[test]
    fn judged_index_is_as_documented() {
        let i = judged_index(NOW);
        assert_eq!(v(&i, r"C:\code\app"), review(RuleId::Default));
        assert_eq!(v(&i, r"C:\code\app\src\main.ts"), review(RuleId::Default));
        assert_eq!(v(&i, r"C:\code\app\node_modules"), safe(RuleId::NodeModules));
        assert_eq!(v(&i, r"C:\code\app\node_modules\x\index.js"), safe(RuleId::NodeModules));
        assert_eq!(v(&i, r"C:\Windows\notepad.exe"), keep(RuleId::System));
        assert_eq!(v(&i, r"C:\media\clip.mp4"), review(RuleId::Default));
        assert_eq!(v(&i, r"C:\j"), review(RuleId::Link));
        assert_eq!(i.info(find(&i, r"C:\code\app\node_modules")).unwrap().disk_size, 100);
        assert_eq!(i.info(find(&i, r"C:\")).unwrap().disk_size, 662);
    }

    #[test]
    fn a_builder_can_start_from_what_an_earlier_scan_knew() {
        // The plain builder call the scanner makes, without the fixture's help.
        let whole = with_project(vec![]).finish(&[]);
        let above = whole.inherited(find(&whole, r"C:\code\app\node_modules")).unwrap();
        let mut builder = IndexBuilder::inheriting(r"C:\code\app\node_modules".into(), Classifier::new(vec![]), above);
        let root = builder.root();
        builder.add_listing(root, vec![file("a.js", 0, 3)]);
        let i = builder.finish(&[], 0);
        assert_eq!(v(&i, r"C:\code\app\node_modules\a.js"), safe(RuleId::NodeModules));
    }

    // Links that point in.

    fn witness(path: &str, target: &str) -> Witness {
        Witness { path: path.into(), target: Some(target.into()) }
    }

    /// The project of `with_project`, and `C:\other\j` linking to `target`.
    fn linked_from_elsewhere(target: &str) -> Index {
        let mut t = with_project(vec![]);
        t.list(r"C:\other", vec![link("j", target)]);
        t.finish(&[])
    }

    #[test]
    fn a_link_from_elsewhere_downgrades() {
        let i = linked_from_elsewhere(r"C:\code\app\node_modules\x");
        for path in [r"C:\code\app\node_modules", r"C:\code\app\node_modules\x", r"C:\code\app\node_modules\x\index.js"] {
            assert_eq!(v(&i, path), review(RuleId::LinkedInto), "{path}");
        }
        let seen = [witness(r"C:\other\j", r"C:\code\app\node_modules\x")];
        assert_eq!(i.witnesses(find(&i, r"C:\code\app\node_modules")), seen);
        assert_eq!(i.witnesses(find(&i, r"C:\code\app\node_modules\x\index.js")), seen);
        assert_eq!(v(&i, r"C:\other\j"), review(RuleId::Link));
        assert_eq!(v(&i, r"C:\code\app"), review(RuleId::Default));
    }

    /// The project of `with_project`. `C:\w` is a short name for `C:\code`, `C:\v` one for
    /// `C:\w`, and `C:\loop` leads nowhere but to itself.
    fn with_aliases() -> Tree {
        let mut t = Tree::new(r"C:\", vec![]);
        let aliases = [link("w", r"C:\code"), link("v", r"\w"), link("loop", r"C:\loop\on")];
        t.list(r"C:\", [dir("code", 0), dir("other", 0)].into_iter().chain(aliases).collect());
        t.list(r"C:\code", vec![dir("app", 0)]);
        project(&mut t, r"C:\code\app");
        t
    }

    #[test]
    fn a_link_that_goes_through_another_link_still_counts() {
        for target in [r"C:\w\app\node_modules\x", r"C:\V\app\node_modules"] {
            let mut t = with_aliases();
            t.list(r"C:\other", vec![link("j", target)]);
            let i = t.finish(&[]);
            let node_modules = find(&i, r"C:\code\app\node_modules");
            assert_eq!(v(&i, r"C:\code\app\node_modules"), review(RuleId::LinkedInto), "{target}");
            assert_eq!(i.links_into(node_modules, 5), (vec![witness(r"C:\other\j", target)], 1));

            // Scanned alone, the folder and the project around it still know.
            let above = i.inherited(node_modules).unwrap();
            let root = r"C:\code\app\node_modules";
            let inner = Tree::inheriting(root, Classifier::new(vec![]), above).finish(&[]);
            assert_eq!(inner.links_into(inner.root(), 5).0.iter().filter(|l| l.path == r"C:\other\j").count(), 1);
            let mut alone = Tree::inheriting(r"C:\code\app", Classifier::new(vec![]), i.inherited(find(&i, r"C:\code\app")).unwrap());
            project(&mut alone, r"C:\code\app");
            assert_eq!(v(&alone.finish(&[]), r"C:\code\app\node_modules"), review(RuleId::LinkedInto), "{target}");
        }
    }

    #[test]
    fn a_link_inside_a_folder_scanned_alone_may_go_out_and_back_in() {
        let whole = with_aliases().finish(&[]);
        let mut alone = Tree::inheriting(r"C:\code\app", Classifier::new(vec![]), whole.inherited(find(&whole, r"C:\code\app")).unwrap());
        let k = link("k", r"C:\w\app\node_modules\x");
        alone.list(r"C:\code\app", vec![file("package.json", 0, 1), file("pnpm-lock.yaml", 0, 1), dir("node_modules", 0), k]);
        alone.list(r"C:\code\app\node_modules", vec![dir("x", 0)]);
        assert_eq!(v(&alone.finish(&[]), r"C:\code\app\node_modules"), review(RuleId::LinkedInto));
    }

    #[test]
    fn a_link_at_the_folder_itself_downgrades_and_letter_case_does_not_matter() {
        let i = linked_from_elsewhere(r"c:\CODE\App\NODE_MODULES");
        assert_eq!(v(&i, r"C:\code\app\node_modules"), review(RuleId::LinkedInto));
        assert_eq!(v(&i, r"C:\code\app\node_modules\x\index.js"), review(RuleId::LinkedInto));
    }

    #[test]
    fn a_link_to_a_missing_place_inside_still_counts() {
        let i = linked_from_elsewhere(r"C:\code\app\node_modules\gone\deeper");
        assert_eq!(v(&i, r"C:\code\app\node_modules"), review(RuleId::LinkedInto));
    }

    #[test]
    fn a_link_into_a_review_or_keep_folder_changes_nothing() {
        let mut t = Tree::new(r"C:\", vec![ruled(r"C:\Windows", RuleId::System)]);
        t.list(r"C:\", vec![dir("code", 0), dir("Windows", 0), dir("media", 0), dir("other", 0)]);
        t.list(r"C:\code", vec![dir("app", 0)]);
        project(&mut t, r"C:\code\app");
        t.list(r"C:\Windows", vec![file("notepad.exe", 0, 50)]).list(r"C:\media", vec![file("clip.mp4", 0, 500)]);
        t.list(
            r"C:\other",
            vec![
                link("a", r"C:\media"),
                link("b", r"C:\Windows\notepad.exe"),
                // The folder around a safe one: the link does not point into the safe one.
                link("c", r"C:\code\app"),
                // A name that only starts like the safe folder's.
                link("d", r"C:\code\app\node_modules_old\x"),
            ],
        );
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\media\clip.mp4"), review(RuleId::Default));
        assert_eq!(v(&i, r"C:\Windows\notepad.exe"), keep(RuleId::System));
        assert_eq!(v(&i, r"C:\code\app\node_modules"), safe(RuleId::NodeModules));
        assert!(i.witnesses(find(&i, r"C:\media")).is_empty());
        assert!(i.witnesses(find(&i, r"C:\code\app\node_modules")).is_empty());
        assert_eq!(i.links_into(find(&i, r"C:\code\app\node_modules"), 5).1, 0);
        assert_eq!(i.links_into(find(&i, r"C:\code\app"), 5).1, 2);
    }

    #[test]
    fn a_link_memoger_cannot_place_changes_nothing() {
        // ponytail limits: a volume name and a network path are not resolved.
        for target in [r"Volume{0e8d6cbb-0000-0000-0000-100000000000}\code\app\node_modules", r"UNC\server\share\x", "", r"\\server\share\x"] {
            let i = linked_from_elsewhere(target);
            assert_eq!(v(&i, r"C:\code\app\node_modules"), safe(RuleId::NodeModules), "{target:?}");
        }
        // More steps up than there are folders: stays at the drive, and still finds the folder.
        let i = linked_from_elsewhere(r"..\..\..\..\code\app\node_modules\x");
        assert_eq!(v(&i, r"C:\code\app\node_modules"), review(RuleId::LinkedInto));
    }

    #[test]
    fn a_link_inside_the_same_folder_does_not_count() {
        let i = links(); // node_modules\dep -> node_modules\.pnpm\dep
        assert_eq!(v(&i, r"C:\code\app\node_modules"), safe(RuleId::NodeModules));
        assert_eq!(v(&i, r"C:\code\app\node_modules\dep"), safe(RuleId::NodeModules));
        assert!(i.witnesses(find(&i, r"C:\code\app\node_modules")).is_empty());

        // The same for a safe folder that is nobody's build output.
        let mut t = Tree::new(r"C:\", vec![ruled(r"C:\store", RuleId::PackageCache)]);
        t.list(r"C:\", vec![dir("store", 0)]);
        t.list(r"C:\store", vec![dir("files", 0), link("latest", r"C:\store\files")]);
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\store"), safe(RuleId::PackageCache));
        assert_eq!(v(&i, r"C:\store\latest"), safe(RuleId::PackageCache));
    }

    /// A pnpm-style workspace: `C:\mono` is a repository whose node_modules holds the real
    /// packages, and `packages\web\node_modules\dep` links to one of them. `C:\other` is not
    /// listed yet.
    fn workspace() -> Tree {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("mono", 0), dir("other", 0)]);
        t.list(r"C:\mono", vec![dir(".git", 0), file("package.json", 0, 1), dir("node_modules", 0), dir("packages", 0), dir("tools", 0)]);
        t.list(r"C:\mono\node_modules", vec![dir(".pnpm", 0)]);
        t.list(r"C:\mono\node_modules\.pnpm", vec![dir("dep", 0)]);
        t.list(r"C:\mono\node_modules\.pnpm\dep", vec![file("index.js", 0, 100)]);
        t.list(r"C:\mono\packages", vec![dir("web", 0)]);
        t.list(r"C:\mono\packages\web", vec![file("package.json", 0, 1), dir("node_modules", 0)]);
        t.list(r"C:\mono\packages\web\node_modules", vec![link("dep", r"C:\mono\node_modules\.pnpm\dep")]);
        t
    }

    #[test]
    fn the_workspace_exception_holds() {
        let i = workspace().finish(&[]);
        assert_eq!(v(&i, r"C:\mono\node_modules"), safe(RuleId::NodeModules));
        assert_eq!(v(&i, r"C:\mono\node_modules\.pnpm\dep\index.js"), safe(RuleId::NodeModules));
        assert_eq!(v(&i, r"C:\mono\packages\web\node_modules"), safe(RuleId::NodeModules));
        assert_eq!(v(&i, r"C:\mono\packages\web\node_modules\dep"), safe(RuleId::NodeModules));
        assert!(i.witnesses(find(&i, r"C:\mono\node_modules")).is_empty());
    }

    #[test]
    fn a_link_from_another_project_still_downgrades() {
        let mut t = workspace();
        t.list(r"C:\other", vec![file("package.json", 0, 1), file("yarn.lock", 0, 1), dir("node_modules", 0)]);
        t.list(r"C:\other\node_modules", vec![link("dep", r"C:\mono\node_modules\.pnpm\dep")]);
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\mono\node_modules"), review(RuleId::LinkedInto));
        assert_eq!(v(&i, r"C:\mono\node_modules\.pnpm\dep\index.js"), review(RuleId::LinkedInto));
        // Only the link from the other project is the reason; the workspace's own is not.
        let seen = [witness(r"C:\other\node_modules\dep", r"C:\mono\node_modules\.pnpm\dep")];
        assert_eq!(i.witnesses(find(&i, r"C:\mono\node_modules")), seen);
        // The folders the links sit in lose nothing.
        assert_eq!(v(&i, r"C:\other\node_modules"), safe(RuleId::NodeModules));
        assert_eq!(v(&i, r"C:\mono\packages\web\node_modules"), safe(RuleId::NodeModules));
    }

    #[test]
    fn the_exception_needs_two_build_outputs_of_one_project() {
        // A link from a plain folder of the same repository is not covered.
        let mut t = workspace();
        t.list(r"C:\mono\tools", vec![link("dep", r"C:\mono\node_modules\.pnpm\dep")]);
        assert_eq!(v(&t.finish(&[]), r"C:\mono\node_modules"), review(RuleId::LinkedInto));
    }

    #[test]
    fn the_exception_is_only_for_build_output() {
        // A cache its maker tagged, inside the project: no install command recreates it, so a
        // link between it and node_modules counts in both directions.
        let tagged = |from: &str, to: &str| {
            let mut t = Tree::new(r"C:\", vec![]);
            t.list(r"C:\", vec![dir("app", 0)]);
            t.list(r"C:\app", vec![dir(".git", 0), file("package.json", 0, 1), dir("node_modules", 0), dir("cache", 0)]);
            t.list(r"C:\app\node_modules", vec![dir("x", 0)]);
            t.list(r"C:\app\cache", vec![file("CACHEDIR.TAG", 0, 43), dir("blob", 0)]);
            t.tag(r"C:\app\cache");
            let (folder, _) = from.rsplit_once('\\').unwrap();
            t.list(folder, vec![link("j", to)]);
            t.finish(&[])
        };
        let i = tagged(r"C:\app\node_modules\x\j", r"C:\app\cache\blob");
        assert_eq!(v(&i, r"C:\app\cache"), review(RuleId::LinkedInto));
        assert_eq!(v(&i, r"C:\app\node_modules"), safe(RuleId::NodeModules));
        let i = tagged(r"C:\app\cache\blob\j", r"C:\app\node_modules\x");
        assert_eq!(v(&i, r"C:\app\node_modules"), review(RuleId::LinkedInto));
        assert_eq!(v(&i, r"C:\app\cache"), safe(RuleId::CacheDirTag));
    }

    #[test]
    fn a_relative_link_target_is_resolved() {
        let mut t = workspace();
        t.list(r"C:\mono\tools", vec![dir("cli", 0)]);
        t.list(r"C:\mono\tools\cli", vec![link("dep", r"..\..\node_modules\.pnpm\.\dep")]);
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\mono\node_modules"), review(RuleId::LinkedInto));
        // The witness shows the target as the link holds it.
        let seen = [witness(r"C:\mono\tools\cli\dep", r"..\..\node_modules\.pnpm\.\dep")];
        assert_eq!(i.witnesses(find(&i, r"C:\mono\node_modules")), seen);

        // From the root of the link's own drive, and with forward slashes.
        for target in [r"\mono\node_modules\.pnpm", "C:/mono/node_modules/.pnpm/dep"] {
            let mut t = workspace();
            t.list(r"C:\other", vec![link("j", target)]);
            assert_eq!(v(&t.finish(&[]), r"C:\mono\node_modules"), review(RuleId::LinkedInto), "{target}");
        }
    }

    #[test]
    fn a_link_into_a_package_cache_downgrades_it() {
        let mut t = Tree::new(r"C:\", vec![ruled(r"C:\store", RuleId::PackageCache)]);
        t.list(r"C:\", vec![dir("app", 0), dir("store", 0)]);
        t.list(r"C:\app", vec![file("package.json", 0, 1), file("bun.lock", 0, 1), dir("node_modules", 0)]);
        t.list(r"C:\app\node_modules", vec![link("x", r"C:\store\links\x")]);
        t.list(r"C:\store", vec![dir("links", 0)]).list(r"C:\store\links", vec![dir("x", 0)]);
        t.list(r"C:\store\links\x", vec![file("index.js", 0, 100)]);
        let i = t.finish(&[]);
        assert_eq!(v(&i, r"C:\store"), review(RuleId::LinkedInto));
        assert_eq!(v(&i, r"C:\store\links\x\index.js"), review(RuleId::LinkedInto));
        assert_eq!(v(&i, r"C:\app\node_modules"), safe(RuleId::NodeModules));
        assert_eq!(v(&i, r"C:\app\node_modules\x"), safe(RuleId::NodeModules));
    }

    #[test]
    fn a_link_at_a_safe_file_downgrades_the_file() {
        let old = |e| aged(e, NOW, 30, 30);
        let mut t = Tree::new(r"C:\", vec![ruled(r"C:\Temp", RuleId::Temp)]);
        t.list(r"C:\", vec![dir("Temp", 0), dir("other", 0)]);
        t.list(r"C:\Temp", vec![old(file("a.tmp", 0, 5)), old(file("b.tmp", 0, 5))]);
        t.list(r"C:\other", vec![link("j", r"C:\Temp\a.tmp")]);
        let i = t.finish_at(&[], NOW);
        assert_eq!(v(&i, r"C:\Temp\a.tmp"), review(RuleId::LinkedInto));
        assert_eq!(v(&i, r"C:\Temp\b.tmp"), safe(RuleId::TempOld));
        assert_eq!(i.witnesses(find(&i, r"C:\Temp\a.tmp")), [witness(r"C:\other\j", r"C:\Temp\a.tmp")]);
    }

    #[test]
    fn links_into_lists_what_points_at_an_item() {
        let i = linked_from_elsewhere(r"C:\code\app\node_modules\x");
        let seen = vec![witness(r"C:\other\j", r"C:\code\app\node_modules\x")];
        assert_eq!(i.links_into(find(&i, r"C:\code\app"), 5), (seen.clone(), 1));
        assert_eq!(i.links_into(find(&i, r"C:\code\app\node_modules\x"), 5), (seen.clone(), 1));
        assert_eq!(i.links_into(find(&i, r"C:\"), 5), (vec![], 0), "the link is inside the drive itself");
        assert_eq!(i.links_into(find(&i, r"C:\other"), 5), (vec![], 0));
        assert_eq!(i.links_into(find(&i, r"C:\code\app\package.json"), 5), (vec![], 0));
        assert_eq!(i.links_into(find(&i, r"C:\other\j"), 5), (vec![], 0), "a link is not what it points at");
        assert_eq!(i.links_into(NodeId(9_999), 5), (vec![], 0));

        // A link inside the item itself is not listed; the same link is, for a folder it is outside of.
        let i = links();
        assert_eq!(i.links_into(find(&i, r"C:\code\app\node_modules"), 5), (vec![], 0));
        let inner = vec![witness(r"C:\code\app\node_modules\dep", r"C:\code\app\node_modules\.pnpm\dep")];
        assert_eq!(i.links_into(find(&i, r"C:\code\app\node_modules\.pnpm"), 5), (inner, 1));

        // The workspace's own link changes no verdict, and is still listed.
        let i = workspace().finish(&[]);
        let own = vec![witness(r"C:\mono\packages\web\node_modules\dep", r"C:\mono\node_modules\.pnpm\dep")];
        assert_eq!(i.links_into(find(&i, r"C:\mono\node_modules"), 5), (own, 1));
    }

    #[test]
    fn a_folder_names_five_links_and_counts_them_all() {
        let mut t = with_project(vec![]);
        t.list(r"C:\other", (0..7).map(|n| link(&format!("j{n}"), r"C:\code\app\node_modules\x")).collect());
        let i = t.finish(&[]);
        let node_modules = find(&i, r"C:\code\app\node_modules");
        assert_eq!(i.witnesses(node_modules).len(), 5);
        assert_eq!(i.witnesses(node_modules)[0], witness(r"C:\other\j0", r"C:\code\app\node_modules\x"));
        let (listed, all) = i.links_into(node_modules, 3);
        assert_eq!((listed.len(), all), (3, 7));
        assert_eq!(listed[2], witness(r"C:\other\j2", r"C:\code\app\node_modules\x"));
    }

    #[test]
    fn a_folder_scanned_alone_remembers_links_from_outside() {
        let whole = linked_from_elsewhere(r"C:\code\app\node_modules\x");
        let seen = [witness(r"C:\other\j", r"C:\code\app\node_modules\x")];
        let above = whole.inherited(find(&whole, r"C:\code\app")).unwrap();
        let mut alone = Tree::inheriting(r"C:\code\app", Classifier::new(vec![]), above);
        project(&mut alone, r"C:\code\app");
        let i = alone.finish(&[]);
        assert_eq!(v(&i, r"C:\code\app\node_modules"), review(RuleId::LinkedInto));
        assert_eq!(v(&i, r"C:\code\app\node_modules\x\index.js"), review(RuleId::LinkedInto));
        assert_eq!(i.witnesses(find(&i, r"C:\code\app\node_modules")), seen);
        assert_eq!(i.links_into(find(&i, r"C:\code\app\node_modules"), 5), (seen.to_vec(), 1));
        assert_eq!(i.links_into(find(&i, r"C:\code\app\package.json"), 5), (vec![], 0));

        // And one scan further down, from the scan that only knew it second-hand.
        let above = i.inherited(find(&i, r"C:\code\app\node_modules")).unwrap();
        let mut deeper = Tree::inheriting(r"C:\code\app\node_modules", Classifier::new(vec![]), above);
        deeper.list(r"C:\code\app\node_modules", vec![dir("x", 0)]);
        let i = deeper.finish(&[]);
        assert_eq!(v(&i, r"C:\code\app\node_modules"), review(RuleId::Default), "it was not Safe, so nothing vouches for it");
        assert_eq!(i.links_into(i.root(), 5), (seen.to_vec(), 1));

        // A folder the link does not point into hears nothing of it.
        let mut t = with_project(vec![]);
        t.list(r"C:\other", vec![link("j", r"C:\code\app\node_modules\x"), dir("d", 0)]);
        let whole = t.finish(&[]);
        let above = whole.inherited(find(&whole, r"C:\other\d")).unwrap();
        let mut alone = Tree::inheriting(r"C:\other\d", Classifier::new(vec![]), above);
        alone.list(r"C:\other\d", vec![]);
        let i = alone.finish(&[]);
        assert_eq!(i.links_into(i.root(), 5), (vec![], 0));
    }

    #[test]
    fn the_workspace_exception_survives_a_folder_scan() {
        let whole = workspace().finish(&[]);
        let above = whole.inherited(find(&whole, r"C:\mono\node_modules")).unwrap();
        let mut alone = Tree::inheriting(r"C:\mono\node_modules", Classifier::new(vec![]), above);
        alone.list(r"C:\mono\node_modules", vec![dir(".pnpm", 0)]);
        alone.list(r"C:\mono\node_modules\.pnpm", vec![dir("dep", 0)]);
        let i = alone.finish(&[]);
        assert_eq!(v(&i, r"C:\mono\node_modules"), safe(RuleId::NodeModules));
        assert_eq!(v(&i, r"C:\mono\node_modules\.pnpm\dep"), safe(RuleId::NodeModules));
    }

    #[test]
    #[ignore = "a timing: cargo test --release -- --ignored"]
    fn two_hundred_thousand_links_settle_within_two_seconds() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("mono", 0)]);
        t.list(r"C:\mono", vec![dir(".git", 0), file("package.json", 0, 1), dir("node_modules", 0), dir("packages", 0)]);
        t.list(r"C:\mono\node_modules", vec![dir(".pnpm", 0)]);
        t.list(r"C:\mono\node_modules\.pnpm", (0..100).map(|n| dir(&format!("dep{n}"), 0)).collect());
        t.list(r"C:\mono\packages", (0..2_000).map(|n| dir(&format!("p{n}"), 0)).collect());
        for package in 0..2_000 {
            let root = format!(r"C:\mono\packages\p{package}");
            t.list(&root, vec![file("package.json", 0, 1), dir("node_modules", 0)]);
            let links = (0..100).map(|n| link(&format!("dep{n}"), &format!(r"C:\mono\node_modules\.pnpm\dep{n}")));
            t.list(&format!(r"{root}\node_modules"), links.collect());
        }
        let started = std::time::Instant::now();
        let i = t.finish(&[]);
        let took = started.elapsed();
        assert_eq!(v(&i, r"C:\mono\node_modules"), safe(RuleId::NodeModules));
        assert_eq!(i.links_into(find(&i, r"C:\mono\node_modules"), 5).1, 200_000);
        assert!(took < std::time::Duration::from_secs(2), "took {took:?}");
    }
}
