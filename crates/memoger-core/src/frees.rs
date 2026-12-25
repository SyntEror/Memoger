//! What removing something really gives back.
//!
//! A file with several hard links only leaves the disk when every one of its names goes. So
//! one project's `node_modules` can show gigabytes and free almost nothing, because the same
//! files are also linked from the package store and from other projects.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use rayon::prelude::*;
use serde::Serialize;

use crate::index::{Arena, Index, NONE, NodeId, NodeKind};
use crate::rules::{RuleId, Verdict};
use crate::zone::OwnerKind;

/// Fills in, for every folder, what removing it alone gives back and how much of that is Safe.
/// `IndexBuilder::finish` calls it after the verdicts are settled.
// ponytail: on a whole-drive scan the scan's own hard links are trusted; a link inside a folder
// Windows refused to list would make Frees too high. Ask Windows for real link counts there too
// if it ever shows
pub(crate) fn sum_up(arena: &mut Arena) {
    let safe = |arena: &Arena, id: u32| RuleId::from_u8(arena.rules[id as usize]).verdict() == Verdict::Safe;
    // A shared file counts once, at the lowest folder that holds every one of its names, and
    // as Safe only when every one of its names is.
    for file in 0..arena.shared.len() {
        let names = arena.shared.names(file);
        let bytes = shared_bytes(arena, file);
        let all_safe = names.iter().all(|&name| safe(arena, name));
        let folder = arena.shared.lowest_folder(file);
        let dir = &mut arena.dirs[arena.nodes[folder as usize].dir as usize];
        dir.frees += bytes;
        dir.reclaimable += if all_safe { bytes } else { 0 };
    }
    // Children have higher ids than their parent: from the end, every folder is complete
    // before it is added to the folder around it.
    for id in (1..arena.nodes.len()).rev() {
        let node = &arena.nodes[id];
        let (frees, reclaimable) = match node.kind() {
            NodeKind::Dir => {
                let dir = &arena.dirs[node.dir as usize];
                (dir.frees, dir.reclaimable)
            }
            NodeKind::File if !node.is_shared() => (node.disk_size, if safe(arena, id as u32) { node.disk_size } else { 0 }),
            _ => continue,
        };
        let above = &mut arena.dirs[arena.nodes[node.parent as usize].dir as usize];
        above.frees += frees;
        above.reclaimable += reclaimable;
    }
}

/// The bytes of a shared file. They sit at one of its names; the others show zero.
fn shared_bytes(arena: &Arena, file: usize) -> u64 {
    arena.shared.names(file).iter().map(|&name| arena.nodes[name as usize].disk_size).sum()
}

/// What removing all of `items` together gives back. An item inside another counts once.
/// `link_count` is `None` for a whole-drive scan, where every name of a file is in the scan.
/// For a scan of one folder it returns each file's real number of names, and a file counts
/// only when all of them are inside the selection.
pub fn frees_together(index: &Index, items: &[NodeId], link_count: Option<&LinkCount<'_>>) -> u64 {
    let arena = index.arena();
    let mut chosen: Vec<u32> = items.iter().map(|item| item.0).filter(|&id| (id as usize) < arena.nodes.len()).collect();
    chosen.sort_unstable();
    chosen.dedup();
    // Chosen, or inside something chosen.
    let covered = |mut id: u32| {
        while id != NONE {
            if chosen.binary_search(&id).is_ok() {
                return true;
            }
            id = arena.nodes[id as usize].parent;
        }
        false
    };
    let tops: Vec<u32> = chosen.iter().copied().filter(|&id| !covered(arena.nodes[id as usize].parent)).collect();

    let Some(link_count) = link_count else {
        let each: u64 = tops.iter().map(|&id| arena.frees(id)).sum();
        // Shared files whose names are spread over several chosen items: no item frees them
        // alone, all of them together do.
        // ponytail: looks at every shared file on each call; index them by folder if a
        // selection on a drive with millions of hard links feels slow
        let spread = (0..arena.shared.len())
            .filter(|&file| !covered(arena.shared.lowest_folder(file)) && arena.shared.names(file).iter().all(|&name| covered(name)));
        return each + spread.map(|file| shared_bytes(arena, file)).sum::<u64>();
    };

    // A scan of one folder cannot see names outside it, so Windows is asked about every file
    // that takes space: `plain` holds the ones the scan saw one name of.
    let mut plain: Vec<u32> = Vec::new();
    // Per shared file: how many of its names are chosen, and one of them.
    let mut shared: HashMap<usize, (u32, u32)> = HashMap::new();
    let mut walk = tops;
    while let Some(id) = walk.pop() {
        let node = &arena.nodes[id as usize];
        match node.kind() {
            NodeKind::Dir => walk.extend(arena.children(id).iter().map(|child| child.0)),
            NodeKind::Link => {}
            NodeKind::File => match arena.shared.file_of(id).filter(|_| node.is_shared()) {
                Some(file) => shared.entry(file).or_insert((0, id)).0 += 1,
                None if node.disk_size > 0 => plain.push(id),
                None => {}
            },
        }
    }
    let names_of = |id: u32| link_count(&arena.path(id));
    let alone: u64 = plain.par_iter().filter(|&&id| names_of(id) == Some(1)).map(|&id| arena.nodes[id as usize].disk_size).sum();
    let together = shared.into_iter().map(|(file, (chosen, name))| match shared_bytes(arena, file) {
        0 => 0,
        bytes if names_of(name) == Some(chosen) => bytes,
        _ => 0,
    });
    alone + together.sum::<u64>()
}

/// `frees_together`, asking Windows for real link counts unless the scan is of a whole drive.
pub fn frees_on_disk(index: &Index, items: &[NodeId]) -> u64 {
    frees_together(index, items, link_counts(index))
}

/// Asks Windows how many names a file has. `None` for a whole-drive scan, which saw them all.
pub(crate) fn link_counts(index: &Index) -> Option<&'static LinkCount<'static>> {
    let whole_drive = index.arena().root_path.parent().is_none();
    (!whole_drive).then_some(&|file| crate::winfs::link_count(file).ok())
}

pub type LinkCount<'a> = dyn Fn(&Path) -> Option<u32> + Sync + 'a;

/// What several groups of items free, settled in one pass over the scan. `frees_together` asks
/// about one selection; this is for asking about hundreds at once.
pub(crate) struct Groups {
    /// Per group: what removing it alone gives back.
    pub alone: Vec<u64>,
    /// Shared files whose every name is in some group, but not all in the same one: the bytes,
    /// and the groups that have to go together to free them.
    pub spread: Vec<(u64, Vec<u32>)>,
}

/// Settles `count` groups. `items` says which group an item, and everything in it, is in; of
/// an item inside another the inner one's own group counts. `link_count` is as in
/// `frees_together`.
pub(crate) fn settle(index: &Index, items: &[(NodeId, u32)], count: usize, link_count: Option<&LinkCount<'_>>) -> Groups {
    let arena = index.arena();
    let mut group_of = vec![NONE; arena.nodes.len()];
    for &(item, group) in items {
        group_of[item.0 as usize] = group;
    }
    let mut alone = vec![0u64; count];
    let mut plain: Vec<u32> = Vec::new();
    // A folder comes before everything in it.
    for id in 0..arena.nodes.len() {
        let node = &arena.nodes[id];
        if group_of[id] == NONE && node.parent != NONE {
            group_of[id] = group_of[node.parent as usize];
        }
        if group_of[id] == NONE || node.kind() != NodeKind::File || node.is_shared() || node.disk_size == 0 {
            continue;
        }
        if link_count.is_some() { plain.push(id as u32) } else { alone[group_of[id] as usize] += node.disk_size }
    }
    let has_names = |id: u32, names: u32| link_count.is_none_or(|ask| ask(&arena.path(id)) == Some(names));
    plain = plain.into_par_iter().filter(|&id| has_names(id, 1)).collect();
    for id in plain {
        alone[group_of[id as usize] as usize] += arena.nodes[id as usize].disk_size;
    }
    let shared: Vec<(u64, Vec<u32>)> = (0..arena.shared.len())
        .into_par_iter()
        .filter_map(|file| {
            let names = arena.shared.names(file);
            if names.iter().any(|&name| group_of[name as usize] == NONE) {
                return None;
            }
            let mut groups: Vec<u32> = names.iter().map(|&name| group_of[name as usize]).collect();
            groups.sort_unstable();
            groups.dedup();
            let bytes = shared_bytes(arena, file);
            (bytes > 0 && has_names(names[0], names.len() as u32)).then_some((bytes, groups))
        })
        .collect();
    let mut spread = Vec::new();
    for (bytes, groups) in shared {
        if let [one] = groups[..] { alone[one as usize] += bytes } else { spread.push((bytes, groups)) }
    }
    Groups { alone, spread }
}

/// A place the files of a row are also linked from.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedPlace {
    pub label: String,
    pub bytes: u64,
}

/// How many files `shared_with` looks at before it stops and says its answer is partial.
const LOOKED_AT: usize = 250_000;

/// Where the files in this row are also linked from, largest first, at most five places. A place
/// is the other name's owner, or the top-level folder it sits in. `partial` is true when the row
/// holds more than 250,000 files and only that many were looked at.
pub fn shared_with(index: &Index, id: NodeId) -> (Vec<SharedPlace>, bool) {
    shared_with_within(index, id, LOOKED_AT)
}

fn shared_with_within(index: &Index, id: NodeId, limit: usize) -> (Vec<SharedPlace>, bool) {
    let arena = index.arena();
    if id.0 as usize >= arena.nodes.len() {
        return (Vec::new(), false);
    }
    // A place, before it has a label: an owner, or else an item directly in the scan's root.
    let place_of = |name: u32| {
        let owner = arena.nodes[name as usize].owner;
        let mut top = name;
        while owner == 0 && top != 0 && arena.nodes[top as usize].parent != 0 {
            top = arena.nodes[top as usize].parent;
        }
        (owner, if owner == 0 { top } else { NONE })
    };
    let mut by_place: HashMap<(u32, u32), u64> = HashMap::new();
    let mut done: HashSet<usize> = HashSet::new();
    let (mut looked_at, mut partial) = (0usize, false);
    let mut walk = vec![id.0];
    while let Some(at) = walk.pop() {
        let node = &arena.nodes[at as usize];
        match node.kind() {
            // Reversed, so files come up in the order they were listed.
            NodeKind::Dir => walk.extend(arena.children(at).iter().rev().map(|child| child.0)),
            NodeKind::Link => {}
            NodeKind::File => {
                if looked_at == limit {
                    partial = true;
                    break;
                }
                looked_at += 1;
                let Some(file) = arena.shared.file_of(at).filter(|file| node.is_shared() && done.insert(*file)) else { continue };
                let outside = arena.shared.names(file).iter().filter(|&&name| name != id.0 && !arena.is_under(name, &[id.0]));
                // Two names in one place are one place.
                let places: HashSet<(u32, u32)> = outside.map(|&name| place_of(name)).collect();
                let bytes = shared_bytes(arena, file);
                places.into_iter().for_each(|place| *by_place.entry(place).or_default() += bytes);
            }
        }
    }
    // An owner and a folder can carry the same name: one line for both. The flag says it is
    // not a package store: of places with as many bytes, the store explains the sharing best.
    let mut by_label: HashMap<String, (u64, bool)> = HashMap::new();
    for ((owner, top), bytes) in by_place {
        let label = match owner.checked_sub(1) {
            Some(owner) => arena.owners[owner as usize].name.clone(),
            None if arena.nodes[top as usize].kind() == NodeKind::Dir && top != 0 => arena.name(top).to_owned(),
            // A file that sits in the scan's root itself.
            None => arena.root_path.to_string_lossy().into_owned(),
        };
        let place = by_label.entry(label).or_insert((0, true));
        place.0 += bytes;
        place.1 &= owner.checked_sub(1).is_none_or(|at| arena.owners[at as usize].kind != OwnerKind::ToolCache);
    }
    let mut places: Vec<(String, (u64, bool))> = by_label.into_iter().collect();
    places.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(a.1.1.cmp(&b.1.1)).then_with(|| a.0.cmp(&b.0)));
    places.truncate(5);
    (places.into_iter().map(|(label, (bytes, _))| SharedPlace { label, bytes }).collect(), partial)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{Tree, dir, file, find, judged_index, link, ruled};
    use crate::index::NodeInfo;
    use crate::rules::{RuleId, Verdict};
    use crate::zone::{Owner, OwnerKind, Zone};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn id(i: &Index, path: &str) -> NodeId {
        find(i, path)
    }

    fn info(i: &Index, path: &str) -> NodeInfo {
        i.info(find(i, path)).unwrap()
    }

    /// A package store and two projects. `C:\s\store\f`, `C:\p1\node_modules\f` and
    /// `C:\p2\node_modules\f` are one file of 100 bytes; nothing else takes space. `extra`
    /// may list `C:\docs`.
    fn store_and_two_projects_and(extra: impl FnOnce(&mut Tree)) -> Index {
        let owner = Owner { name: "pnpm store".into(), kind: OwnerKind::ToolCache, confirmed: true };
        let store = Zone { owner: Some(owner), ..ruled(r"C:\s\store", RuleId::PackageCache) };
        let mut t = Tree::new(r"C:\", vec![store]);
        t.list(r"C:\", vec![dir("s", 0), dir("p1", 0), dir("p2", 0), dir("docs", 0)]);
        t.list(r"C:\s", vec![dir("store", 0)]).list(r"C:\s\store", vec![file("f", 7, 100)]);
        for project in [r"C:\p1", r"C:\p2"] {
            t.list(project, vec![file("package.json", 0, 0), file("pnpm-lock.yaml", 0, 0), dir("node_modules", 0)]);
            t.list(&format!(r"{project}\node_modules"), vec![file("f", 7, 100)]);
        }
        extra(&mut t);
        t.finish(&[r"C:\s\store"])
    }

    fn store_and_two_projects() -> Index {
        store_and_two_projects_and(|_| {})
    }

    #[test]
    fn frees_is_the_size_when_nothing_is_shared() {
        let i = judged_index(0);
        let node_modules = info(&i, r"C:\code\app\node_modules");
        assert_eq!((node_modules.frees, node_modules.disk_size), (100, 100));
        let file = info(&i, r"C:\media\clip.mp4");
        assert_eq!((file.frees, file.disk_size), (500, 500));
        let root = info(&i, r"C:\");
        assert_eq!((root.frees, root.disk_size), (662, 662));
        assert_eq!(info(&i, r"C:\j").frees, 0, "a link frees nothing");
    }

    #[test]
    fn one_project_alone_frees_almost_nothing() {
        let i = store_and_two_projects();
        assert_eq!(info(&i, r"C:\p1\node_modules").frees, 0);
        assert_eq!(info(&i, r"C:\s\store").frees, 0);
        assert_eq!(info(&i, r"C:\").frees, 100);
        assert_eq!(frees_together(&i, &[id(&i, r"C:\p1\node_modules")], None), 0);
        assert_eq!(frees_together(&i, &[id(&i, r"C:\p1\node_modules"), id(&i, r"C:\p2\node_modules")], None), 0);
        let all = [id(&i, r"C:\p1\node_modules"), id(&i, r"C:\p2\node_modules"), id(&i, r"C:\s\store")];
        assert_eq!(frees_together(&i, &all, None), 100);
        // The three names chosen one by one are the same thing.
        let names = [id(&i, r"C:\p1\node_modules\f"), id(&i, r"C:\p2\node_modules\f"), id(&i, r"C:\s\store\f")];
        assert_eq!(frees_together(&i, &names, None), 100);
        assert_eq!(frees_together(&i, &names[..2], None), 0);
        // The size still sits at one name, the store's, and shows there.
        assert_eq!(info(&i, r"C:\s\store").disk_size, 100);
        assert_eq!(info(&i, r"C:\p1\node_modules").disk_size, 0);
    }

    #[test]
    fn a_shared_file_frees_nothing_alone_and_its_bytes_where_all_its_names_are() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("a", 0), file("plain.bin", 0, 30)]);
        t.list(r"C:\a", vec![dir("x", 0), dir("y", 0), file("own.bin", 0, 5)]);
        t.list(r"C:\a\x", vec![file("f", 9, 40)]).list(r"C:\a\y", vec![file("f", 9, 40), file("g", 9, 40)]);
        let i = t.finish(&[]);
        for name in [r"C:\a\x\f", r"C:\a\y\f", r"C:\a\y\g"] {
            assert_eq!(info(&i, name).frees, 0, "{name}");
        }
        assert_eq!(info(&i, r"C:\a\x").frees, 0);
        assert_eq!(info(&i, r"C:\a\y").frees, 0, "one of its names is in x");
        assert_eq!(info(&i, r"C:\a").frees, 45, "all three names are in a");
        assert_eq!(info(&i, r"C:\").frees, 75);
        assert_eq!(info(&i, r"C:\plain.bin").frees, 30);
        assert_eq!(frees_together(&i, &[id(&i, r"C:\a\x"), id(&i, r"C:\a\y")], None), 40);
        assert_eq!(frees_together(&i, &[id(&i, r"C:\a\x"), id(&i, r"C:\a\y\f")], None), 0, "g is still there");
    }

    #[test]
    fn reclaimable_counts_shared_bytes_only_when_every_name_is_safe() {
        let i = store_and_two_projects();
        assert_eq!(info(&i, r"C:\p1\node_modules").verdict, Verdict::Safe);
        assert_eq!(info(&i, r"C:\").reclaimable, 100);
        assert_eq!(info(&i, r"C:\p1\node_modules").reclaimable, 0, "alone it frees nothing");
        assert_eq!(info(&i, r"C:\p1").reclaimable, 0);

        // A fourth name where nothing vouches for it.
        let i = store_and_two_projects_and(|t| {
            t.list(r"C:\docs", vec![file("f", 7, 100)]);
        });
        assert_eq!(info(&i, r"C:\docs\f").verdict, Verdict::Review);
        assert_eq!(info(&i, r"C:\").reclaimable, 0);
        assert_eq!(info(&i, r"C:\").frees, 100);
    }

    #[test]
    fn reclaimable_counts_only_what_is_safe() {
        let i = judged_index(0);
        let app = info(&i, r"C:\code\app");
        assert_eq!((app.reclaimable, app.frees), (100, 112));
        let node_modules = info(&i, r"C:\code\app\node_modules");
        assert_eq!((node_modules.reclaimable, node_modules.frees), (100, 100), "a Safe row: its frees");
        assert_eq!(info(&i, r"C:\code\app\node_modules\x\index.js").reclaimable, 100);
        assert_eq!(info(&i, r"C:\media").reclaimable, 0);
        assert_eq!(info(&i, r"C:\media\clip.mp4").reclaimable, 0);
        assert_eq!(info(&i, r"C:\Windows").reclaimable, 0);
        assert_eq!(info(&i, r"C:\").reclaimable, 100);
    }

    #[test]
    fn a_folder_that_lost_its_safe_verdict_is_not_reclaimable() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("app", 0), dir("other", 0)]);
        t.list(r"C:\app", vec![file("package.json", 0, 1), file("yarn.lock", 0, 1), dir("node_modules", 0)]);
        t.list(r"C:\app\node_modules", vec![file("x.js", 0, 100)]);
        t.list(r"C:\other", vec![link("j", r"C:\app\node_modules")]);
        let i = t.finish(&[]);
        let node_modules = info(&i, r"C:\app\node_modules");
        assert_eq!((node_modules.reclaimable, node_modules.frees), (0, 100));
        assert_eq!(info(&i, r"C:\").reclaimable, 0);
    }

    #[test]
    fn no_row_frees_more_than_it_shows_or_reclaims_more_than_it_frees() {
        for i in [judged_index(0), store_and_two_projects()] {
            for id in (0..i.len() as u32).map(NodeId) {
                let info = i.info(id).unwrap();
                assert!(info.reclaimable <= info.frees, "{:?}", i.path(id));
                assert!(info.frees <= info.disk_size, "{:?}", i.path(id));
            }
        }
    }

    #[test]
    fn an_item_inside_another_chosen_item_counts_once() {
        let i = judged_index(0);
        let (app, node_modules) = (id(&i, r"C:\code\app"), id(&i, r"C:\code\app\node_modules"));
        assert_eq!(frees_together(&i, &[app, node_modules], None), frees_together(&i, &[app], None));
        assert_eq!(frees_together(&i, &[node_modules, app, app], None), 112);
        assert_eq!(frees_together(&i, &[], None), 0);
        assert_eq!(frees_together(&i, &[NodeId(9_999)], None), 0, "an id of another scan");
    }

    #[test]
    fn one_item_together_equals_its_own_figure() {
        for i in [judged_index(0), store_and_two_projects()] {
            for id in (0..i.len() as u32).map(NodeId) {
                assert_eq!(frees_together(&i, &[id], None), i.info(id).unwrap().frees, "{:?}", i.path(id));
            }
        }
    }

    #[test]
    fn real_link_counts_decide_on_a_folder_scan() {
        // The scan saw each file once; Windows may know more names outside the scanned folder.
        let i = judged_index(0);
        let app = [id(&i, r"C:\code\app")];
        assert_eq!(frees_together(&i, &app, Some(&|_| Some(1))), 112);
        assert_eq!(frees_together(&i, &app, Some(&|_| Some(2))), 0);
        assert_eq!(frees_together(&i, &app, Some(&|_| None)), 0, "a file that cannot be asked about is not promised");
        let linked_elsewhere = |path: &Path| Some(if path.ends_with("index.js") { 2 } else { 1 });
        assert_eq!(frees_together(&i, &app, Some(&linked_elsewhere)), 12);

        // Two names in the scan, both chosen: freed only if Windows knows no third.
        let i = store_and_two_projects();
        let all = [id(&i, r"C:\p1"), id(&i, r"C:\p2"), id(&i, r"C:\s")];
        assert_eq!(frees_together(&i, &all, Some(&|_| Some(3))), 100);
        assert_eq!(frees_together(&i, &all, Some(&|_| Some(4))), 0);
        assert_eq!(frees_together(&i, &all[..2], Some(&|_| Some(3))), 0);
    }

    #[test]
    fn only_files_that_take_space_are_asked_about() {
        let i = store_and_two_projects(); // four empty proof files, one shared file
        let asked = AtomicUsize::new(0);
        let count = |_: &Path| {
            asked.fetch_add(1, Ordering::Relaxed);
            Some(3)
        };
        assert_eq!(frees_together(&i, &[i.root()], Some(&count)), 100);
        assert_eq!(asked.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn shared_content_names_the_other_places() {
        let i = store_and_two_projects();
        let place = |label: &str, bytes| SharedPlace { label: label.into(), bytes };
        // Largest first; of places of the same size the package store, then by name.
        assert_eq!(shared_with(&i, id(&i, r"C:\p1\node_modules")), (vec![place("pnpm store", 100), place("p2", 100)], false));
        assert_eq!(shared_with(&i, id(&i, r"C:\p1\node_modules\f")), (vec![place("pnpm store", 100), place("p2", 100)], false));
        assert_eq!(shared_with(&i, id(&i, r"C:\s")), (vec![place("p1", 100), place("p2", 100)], false));
        assert_eq!(shared_with(&i, i.root()), (vec![], false), "every name is inside the drive");
        assert_eq!(shared_with(&i, id(&i, r"C:\p1\package.json")), (vec![], false));
        assert_eq!(shared_with(&i, NodeId(9_999)), (vec![], false));
    }

    #[test]
    fn a_place_with_no_owner_is_the_top_level_folder_and_five_are_named() {
        let mut t = Tree::new(r"C:\", vec![]);
        let tops: Vec<String> = (0..7).map(|n| format!("top{n}")).collect();
        t.list(r"C:\", tops.iter().map(|name| dir(name, 0)).chain([dir("row", 0), file("loose", 5, 10)]).collect());
        // top0 holds 70 bytes of the row's files, top1 60, and so on; `loose` sits in the drive itself.
        let sizes: Vec<u64> = (0..7).map(|n| 70 - 10 * n).collect();
        t.list(r"C:\row", (0..7).map(|n| file(&format!("f{n}"), 100 + n, sizes[n as usize])).chain([file("l", 5, 10)]).collect());
        for (n, top) in tops.iter().enumerate() {
            t.list(&format!(r"C:\{top}"), vec![dir("deep", 0)]);
            // Two names of the same file in one place count once.
            let twice = [file("a", 100 + n as u64, sizes[n]), file("b", 100 + n as u64, sizes[n])];
            t.list(&format!(r"C:\{top}\deep"), twice.into_iter().collect());
        }
        let i = t.finish(&[]);
        let (places, partial) = shared_with(&i, id(&i, r"C:\row"));
        let labels: Vec<(&str, u64)> = places.iter().map(|p| (p.label.as_str(), p.bytes)).collect();
        assert_eq!(labels, [("top0", 70), ("top1", 60), ("top2", 50), ("top3", 40), ("top4", 30)]);
        assert!(!partial);
        // Only so many files are looked at; past that the answer says it is incomplete.
        let (places, partial) = shared_with_within(&i, id(&i, r"C:\row"), 2);
        assert_eq!((places.len(), partial), (2, true));
        assert_eq!(shared_with_within(&i, id(&i, r"C:\row"), 8).1, false);
        // Seen from the other side, and a name that sits in the drive itself.
        let place = |label: &str, bytes| SharedPlace { label: label.into(), bytes };
        assert_eq!(shared_with(&i, id(&i, r"C:\top6")), (vec![place("row", 10)], false));
        assert_eq!(shared_with(&i, id(&i, r"C:\row\l")), (vec![place(r"C:\", 10)], false));
    }

    #[test]
    fn other_names_lists_the_other_links() {
        let i = store_and_two_projects();
        let (p1, p2, store) = (id(&i, r"C:\p1\node_modules\f"), id(&i, r"C:\p2\node_modules\f"), id(&i, r"C:\s\store\f"));
        let mut others = i.other_names(p1);
        others.sort();
        let mut expected = vec![p2, store];
        expected.sort();
        assert_eq!(others, expected);
        assert_eq!(i.other_names(store).len(), 2);
        assert!(i.other_names(id(&i, r"C:\p1\package.json")).is_empty());
        assert!(i.other_names(id(&i, r"C:\p1")).is_empty());
        assert!(i.other_names(NodeId(9_999)).is_empty());
    }
}
