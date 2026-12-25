//! What each project could rebuild: its Safe build output, what that frees, and when the
//! project was last worked on.

use std::collections::HashMap;

use crate::frees::{LinkCount, settle};
use crate::index::{Index, NONE, NodeId, NodeKind};
use crate::rules::{RuleId, Verdict};
use crate::zone::PROJECT_SKIP_DIRS;

#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    /// The project's own folder.
    pub root: NodeId,
    pub name: String,
    /// Its topmost Safe build-output folders, in scan order.
    pub folders: Vec<NodeId>,
    /// Their size on disk, and what removing them together, and nothing else, gives back.
    pub size: u64,
    pub frees: u64,
    /// When a file outside its rebuildable folders and `.git` was last changed. `None` when
    /// there is no such file with a date.
    pub last_worked_ms: Option<i64>,
}

/// Every project with Safe build output still in place, what frees the most first.
/// `link_count` is as in `frees_together`, whose figure for `folders` is `frees`.
pub fn projects(index: &Index, link_count: Option<&LinkCount<'_>>) -> Vec<Project> {
    let nodes = index.nodes();
    let rule = |id: usize| index.rule(NodeId(id as u32)).unwrap_or(RuleId::Default);
    let mut projects: Vec<Project> = Vec::new();
    // Owners tell projects apart, also two with the same name.
    let mut by_owner: HashMap<u32, usize> = HashMap::new();
    for (id, node) in nodes.iter().enumerate().skip(1) {
        let topmost = rule(id).is_build_output() && rule(node.parent as usize).verdict() != Verdict::Safe;
        if !topmost || node.kind() != NodeKind::Dir || node.is_gone() {
            continue;
        }
        let id = NodeId(id as u32);
        let Some(root) = index.project_root(id) else { continue };
        let at = *by_owner.entry(node.owner).or_insert_with(|| {
            let name = index.owners()[node.owner as usize - 1].name.clone();
            projects.push(Project { root, name, folders: Vec::new(), size: 0, frees: 0, last_worked_ms: None });
            projects.len() - 1
        });
        projects[at].folders.push(id);
        projects[at].size += node.disk_size;
    }

    let items: Vec<(NodeId, u32)> =
        projects.iter().enumerate().flat_map(|(at, project)| project.folders.iter().map(move |&id| (id, at as u32))).collect();
    let frees = settle(index, &items, projects.len(), link_count).alone;

    // Installs, builds and background fetches change files without anyone working. A build
    // folder that lost its Safe verdict (a link points into it) is still a build folder.
    let mut not_work = vec![false; nodes.len()];
    let mut newest: Vec<u32> = vec![0; projects.len()];
    for (id, node) in nodes.iter().enumerate() {
        let around = node.parent != NONE && not_work[node.parent as usize];
        not_work[id] = around
            || node.kind() == NodeKind::Dir
                && (rule(id).is_build_output()
                    || matches!(rule(id), RuleId::LinkedInto | RuleId::HoldsUnsafe)
                    || PROJECT_SKIP_DIRS.iter().any(|name| name.eq_ignore_ascii_case(index.name(NodeId(id as u32)))));
        if node.kind() == NodeKind::File && !not_work[id] {
            if let Some(&at) = by_owner.get(&node.owner) {
                newest[at] = newest[at].max(node.modified);
            }
        }
    }
    for (at, project) in projects.iter_mut().enumerate() {
        project.frees = frees[at];
        project.last_worked_ms = (newest[at] > 0).then_some(newest[at] as i64 * 1000);
    }
    projects.sort_by(|a, b| (b.frees, b.size).cmp(&(a.frees, a.size)).then(a.root.cmp(&b.root)));
    projects
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{Tree, aged, dir, file, find, project, ruled};
    use crate::frees::frees_together;
    use crate::rules::RuleId;

    const NOW: i64 = 1_797_984_000_000;
    const DAY: i64 = 86_400_000;

    fn on<'a>(all: &'a [Project], index: &Index, path: &str) -> &'a Project {
        all.iter().find(|project| project.root == find(index, path)).unwrap_or_else(|| panic!("{path} is not listed"))
    }

    /// A store and two projects that link one 100-byte file from it. `p2` also has 7 bytes of
    /// its own, and two packages that share one more file of 40 bytes only with each other.
    fn sharing() -> Index {
        let mut t = Tree::new(r"C:\", vec![ruled(r"C:\store", RuleId::PackageCache)]);
        t.list(r"C:\", vec![dir("store", 0), dir("p1", 0), dir("p2", 0)]).list(r"C:\store", vec![file("f", 7, 100)]);
        for path in [r"C:\p1", r"C:\p2"] {
            t.list(path, vec![file("package.json", 0, 0), file("pnpm-lock.yaml", 0, 0), dir(".git", 0), dir("node_modules", 0), dir("web", 0)]);
        }
        t.list(r"C:\p1\node_modules", vec![file("f", 7, 100)]);
        t.list(r"C:\p2\node_modules", vec![file("f", 7, 100), file("own", 0, 7), file("both", 9, 40)]);
        t.list(r"C:\p2\web", vec![file("package.json", 0, 0), dir("node_modules", 0)]);
        t.list(r"C:\p2\web\node_modules", vec![file("both", 9, 40)]);
        t.finish(&[r"C:\store"])
    }

    #[test]
    fn projects_that_share_a_store_each_free_only_their_own() {
        let i = sharing();
        let all = projects(&i, None);
        assert_eq!(all.len(), 2);
        let (p1, p2) = (on(&all, &i, r"C:\p1"), on(&all, &i, r"C:\p2"));
        assert_eq!((p1.frees, p1.folders.len()), (0, 1));
        // Its two folders hold every name of the file they share.
        assert_eq!((p2.frees, p2.folders.len(), p2.name.as_str()), (47, 2, "p2"));
        assert_eq!(all[0].root, p2.root, "what frees the most comes first");
        for project in &all {
            assert_eq!(project.frees, frees_together(&i, &project.folders, None));
        }
        let mut everything: Vec<NodeId> = all.iter().flat_map(|project| project.folders.clone()).collect();
        assert_eq!(frees_together(&i, &everything, None), 47);
        everything.push(find(&i, r"C:\store"));
        assert_eq!(frees_together(&i, &everything, None), 147);
    }

    #[test]
    fn a_scan_of_one_folder_asks_windows_for_the_real_link_counts() {
        let i = sharing();
        // Windows knows of one more name of `both`, outside the scan.
        let count = |path: &std::path::Path| match path.file_name()?.to_str()? {
            "own" => Some(1),
            _ => Some(3),
        };
        let all = projects(&i, Some(&count));
        assert_eq!((on(&all, &i, r"C:\p1").frees, on(&all, &i, r"C:\p2").frees), (0, 7));
        for project in &all {
            assert_eq!(project.frees, frees_together(&i, &project.folders, Some(&count)));
        }
    }

    #[test]
    fn figures_match_frees_on_a_tangle_of_shared_files() {
        // Many files linked from a few folders of a few projects, picked by a fixed recipe.
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", (0..6).map(|p| dir(&format!("p{p}"), 0)).collect());
        let mut pick = 12345u64;
        let mut next = |below: u64| {
            pick = pick.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (pick >> 33) % below
        };
        for p in 0..6 {
            t.list(&format!(r"C:\p{p}"), vec![dir(".git", 0), file("package.json", 0, 1), dir("node_modules", 0), dir("web", 0)]);
            t.list(&format!(r"C:\p{p}\web"), vec![file("package.json", 0, 1), dir("node_modules", 0)]);
            for folder in [format!(r"C:\p{p}\node_modules"), format!(r"C:\p{p}\web\node_modules")] {
                let entries = (0..40).map(|n| {
                    let id = 1 + p * 10 + next(20);
                    file(&format!("f{n}"), id, id * 1000)
                });
                t.list(&folder, entries.collect());
            }
        }
        let i = t.finish(&[]);
        let all = projects(&i, None);
        assert_eq!(all.len(), 6);
        assert!(all.iter().any(|project| project.frees > 0));
        for project in &all {
            assert_eq!(project.folders.len(), 2);
            assert_eq!(project.frees, frees_together(&i, &project.folders, None), "{}", project.name);
        }
    }

    #[test]
    fn only_work_moves_last_worked_on() {
        let days = |name: &str, ago: i64| aged(file(name, 0, 10), NOW, ago, 900);
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("app", 0)]);
        t.list(r"C:\app", vec![days("package.json", 400), days("pnpm-lock.yaml", 400), dir(".git", 0), dir("src", 0), dir("node_modules", 0), dir(".next", 0)]);
        t.list(r"C:\app\.git", vec![days("FETCH_HEAD", 1)]);
        t.list(r"C:\app\src", vec![days("main.ts", 300)]);
        t.list(r"C:\app\node_modules", vec![days("x.js", 2), dir("j", 0)]);
        t.list(r"C:\app\node_modules\j", vec![days("y.js", 2)]);
        t.list(r"C:\app\.next", vec![days("z.js", 1)]);
        let i = t.finish_at(&[], NOW);
        let all = projects(&i, None);
        assert_eq!(all[0].last_worked_ms, Some(NOW - 300 * DAY));
        assert_eq!(all[0].size, 30);
    }

    #[test]
    fn a_link_into_node_modules_does_not_make_an_install_look_like_work() {
        let days = |name: &str, ago: i64| aged(file(name, 0, 10), NOW, ago, 900);
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("app", 0), crate::fixtures::link("j", r"C:\app\node_modules")]);
        t.list(r"C:\app", vec![days("package.json", 300), dir(".git", 0), dir("node_modules", 0), dir("bin", 0), dir("obj", 0), days("a.csproj", 300)]);
        t.list(r"C:\app\node_modules", vec![days("x.js", 2)]);
        t.list(r"C:\app\bin", vec![days("a.dll", 2)]);
        let i = t.finish_at(&[], NOW);
        assert_ne!(i.info(find(&i, r"C:\app\node_modules")).unwrap().verdict, crate::rules::Verdict::Safe);
        let all = projects(&i, None);
        assert_eq!(all[0].last_worked_ms, Some(NOW - 300 * DAY));
        assert!(!all[0].folders.contains(&find(&i, r"C:\app\node_modules")), "only Safe folders count");
    }

    #[test]
    fn a_project_with_nothing_safe_to_rebuild_is_not_listed_and_moved_folders_leave() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("app", 0), dir("plain", 0)]);
        project(&mut t, r"C:\app");
        t.list(r"C:\plain", vec![file("Cargo.toml", 0, 5)]);
        let mut i = t.finish(&[]);
        assert_eq!(projects(&i, None).len(), 1);
        i.mark_gone(find(&i, r"C:\app\node_modules"));
        assert!(projects(&i, None).is_empty());
    }
}
