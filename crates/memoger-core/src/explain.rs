//! Why an item has its verdict, in words the owner can check: the reason, the facts on this
//! PC behind it, how the item comes back, and why it may not be removed.

use serde::Serialize;

use crate::frees::{SharedPlace, shared_with};
use crate::index::{Arena, Index, NONE, NodeId, NodeKind, Witness};
use crate::rules::{Markers, Place, RuleId, Verdict, install_command, rule};
use crate::verdict::markers;
use crate::zone::{Owner, OwnerKind, is_project_marker};

/// How many links, or folders Windows refused, are named one by one.
const NAMED: usize = 5;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Explanation {
    pub verdict: Verdict,
    pub rule: RuleId,
    pub reason: String,
    /// The facts on this PC the verdict rests on, one sentence each.
    pub proof: Vec<String>,
    /// Safe only. A command to type stands between backticks.
    pub comes_back: Option<String>,
    /// Keep only.
    pub place: Option<Place>,
    /// Why this owner: the record or the file that names it. `None` when there is no owner.
    pub owner_evidence: Option<String>,
    pub frees: u64,
    pub shared_with: Vec<SharedPlace>,
    pub shared_partial: bool,
    /// Junctions and symlinks elsewhere that point at this item or into it, one sentence each:
    /// the first five, and how many in all.
    pub links_in: Vec<String>,
    pub links_in_total: u32,
    /// `None` when the item may go on the removal list; otherwise why not.
    pub cannot_remove: Option<String>,
}

pub fn explain(index: &Index, id: NodeId) -> Option<Explanation> {
    let info = index.info(id)?;
    let row = rule(index.rule(id)?);
    let item = Item::new(index, id, row.id);
    let reason = item.fill(row.reason);
    let (links, links_in_total) = index.links_into(id, NAMED);
    let (shared_with, shared_partial) = shared_with(index, id);
    let kept = match item.arena.nodes[id.0 as usize].dir {
        NONE => None,
        dir => Some(item.arena.dirs[dir as usize].kept).filter(|&kept| kept != NONE),
    };
    let cannot_remove = if info.parent.is_none() {
        Some("This is the folder that was scanned.".to_owned())
    } else if info.gone {
        Some("Already in the holding area.".to_owned())
    } else if info.kind == NodeKind::Link {
        Some("A link. Memoger never removes links.".to_owned())
    } else if info.unreadable {
        Some("Windows did not let Memoger read it.".to_owned())
    } else if info.verdict == Verdict::Keep {
        Some(reason.clone())
    } else {
        // A folder nothing vouches for can still hold a program or a part of Windows: it
        // would take them along.
        kept.map(|kept| format!("It holds something that must be kept: {}.", item.path(kept)))
    };
    Some(Explanation {
        verdict: info.verdict,
        rule: row.id,
        proof: item.proof(),
        comes_back: (info.verdict == Verdict::Safe).then(|| item.fill(row.comes_back)),
        place: row.place,
        owner_evidence: info.owner.as_ref().map(|owner| item.owner_evidence(owner)),
        frees: info.frees,
        shared_with,
        shared_partial,
        links_in: links.iter().map(sentence).collect(),
        links_in_total: links_in_total as u32,
        cannot_remove,
        reason,
    })
}

/// "`<link>` points to `<target>`."
fn sentence(link: &Witness) -> String {
    format!("{} points to {}.", link.path, link.target.as_deref().unwrap_or("a place Windows would not name"))
}

/// One item and what its explanation is built from.
struct Item<'a> {
    index: &'a Index,
    arena: &'a Arena,
    id: NodeId,
    rule: RuleId,
    /// The outermost folder (or the item itself) this rule was given to.
    top: u32,
    /// The listing of the folder that holds `top`. `None` when the scan starts at `top`.
    beside: Option<Markers>,
}

impl<'a> Item<'a> {
    fn new(index: &'a Index, id: NodeId, rule: RuleId) -> Self {
        let arena = index.arena();
        let mut top = id.0;
        loop {
            let node = &arena.nodes[top as usize];
            // A known location's own folder, even when it lies inside another of the same kind.
            let located = node.dir != NONE && {
                let ctx = &arena.dirs[node.dir as usize].ctx;
                ctx.zone_root && ctx.rule == rule
            };
            if located || node.parent == NONE || arena.rules[node.parent as usize] != rule as u8 {
                break;
            }
            top = node.parent;
        }
        let holder = arena.nodes[top as usize].parent;
        let beside = (rule.is_build_output() && holder != NONE).then(|| markers(arena, holder));
        Item { index, arena, id, rule, top, beside }
    }

    fn path(&self, id: u32) -> String {
        self.arena.path(id).to_string_lossy().into_owned()
    }

    /// The path of the folder that holds `top`, also when the scan does not reach that far.
    fn holder(&self) -> String {
        let path = self.arena.path(self.top);
        path.parent().unwrap_or(&path).to_string_lossy().into_owned()
    }

    /// The table's words with the blanks filled in, starting with a capital.
    fn fill(&self, template: &str) -> String {
        let mut out = String::new();
        let mut rest = template;
        // One pass, so a folder that is really called `{owner}` stays that.
        while let Some((before, after)) = rest.split_once('{') {
            let Some((blank, after)) = after.split_once('}') else { break };
            out.push_str(before);
            match blank {
                "owner" => match self.index.info(self.id).and_then(|info| info.owner) {
                    Some(owner) => out.push_str(&owner.name),
                    None => out.push_str("the program that made it"),
                },
                "program" => out.push_str(self.index.claimed_by(self.id).unwrap_or("an installed program")),
                "command" => match self.beside.as_ref().and_then(|beside| beside.lockfile) {
                    Some(lockfile) => out.push_str(&format!("`{}`", install_command(Some(lockfile)))),
                    None => out.push_str(install_command(None)),
                },
                "folder" => out.push_str(&self.holder()),
                other => out.push_str(other),
            }
            rest = after;
        }
        out.push_str(rest);
        let mut chars = out.chars();
        chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
    }

    fn proof(&self) -> Vec<String> {
        use RuleId::*;
        let top = self.path(self.top);
        match self.rule {
            Default | YourFiles | Link => Vec::new(),
            NodeModules | CargoTarget | NextBuild | TurboCache | DotnetOutput | PyCache => self.build_output_proof(),
            CacheDirTag => vec![format!("{top} holds a CACHEDIR.TAG file with the standard signature.")],
            Temp | TempOld => {
                // Up to the Temp folder itself, which has another rule than what is old in it.
                let mut at = self.top;
                while at != NONE && !self.is_location(at) {
                    at = self.arena.nodes[at as usize].parent;
                }
                match at {
                    NONE => vec!["It is inside your temporary folder.".to_owned()],
                    temp => vec![format!("{} is your temporary folder.", self.path(temp))],
                }
            }
            InstalledProgram | InstalledGame if self.is_location(self.top) => {
                vec![format!("Windows' list of installed programs, or a launcher's own record, names {top}.")]
            }
            ProgramData => {
                let program = self.index.claimed_by(self.id).unwrap_or("an installed program");
                vec![format!("Its name matches the installed program {program}. No record names this folder itself.")]
            }
            Leftover => {
                let owner = self.index.info(self.id).and_then(|info| info.owner);
                let name = owner.map_or_else(|| self.arena.name(self.top).to_owned(), |owner| owner.name);
                vec![format!("No installed program's name or publisher matches {name}.")]
            }
            CloudSynced => vec![format!("It is inside {top}, which syncs to the cloud.")],
            LinkedInto => self.index.witnesses(self.id).iter().map(sentence).collect(),
            HoldsUnsafe => self.index.witnesses(self.id).iter().map(|w| format!("{} is not safe to remove.", w.path)).collect(),
            Unread => {
                // The refused folder itself, or the ones inside the folder they cost its verdict.
                let within = if self.arena.nodes[self.id.0 as usize].is_unreadable() { self.id.0 } else { self.top };
                let refused = self.arena.unreadable.iter().filter(|&&id| id == within || self.arena.is_under(id, &[within]));
                refused.take(NAMED).map(|&id| format!("{} could not be read.", self.path(id))).collect()
            }
            _ if self.is_location(self.top) => vec![format!("{top} is a location Memoger knows.")],
            _ if self.arena.nodes[self.top as usize].kind() == NodeKind::File => {
                vec![format!("{top} is one of the files Windows keeps at the root of a drive.")]
            }
            // The scan starts below the location.
            _ => vec!["It is inside a location Memoger knows.".to_owned()],
        }
    }

    /// The item is a known location's own folder.
    fn is_location(&self, id: u32) -> bool {
        let dir = self.arena.nodes[id as usize].dir;
        dir != NONE && self.arena.dirs[dir as usize].ctx.zone_root
    }

    fn build_output_proof(&self) -> Vec<String> {
        let Some(beside) = &self.beside else {
            return vec![format!("An earlier scan found the proof beside it, in {}.", self.holder())];
        };
        let inside = markers(self.arena, self.top);
        let found = |yes: bool, name: &str| yes.then(|| name.to_owned());
        let versioned = || beside.lockfile.map(str::to_owned).or(found(beside.git, ".git"));
        let is_bin = self.arena.name(self.top).eq_ignore_ascii_case("bin");
        let needs_git = matches!(self.rule, RuleId::NodeModules | RuleId::NextBuild | RuleId::TurboCache);
        let files: Vec<Option<String>> = match self.rule {
            RuleId::NodeModules | RuleId::NextBuild => vec![found(beside.package_json, "package.json"), versioned()],
            RuleId::TurboCache => {
                vec![found(beside.package_json, "package.json"), found(beside.turbo_json, "turbo.json"), versioned()]
            }
            RuleId::CargoTarget => vec![found(beside.cargo_toml, "Cargo.toml")],
            RuleId::DotnetOutput => vec![beside.csproj.clone(), found(is_bin, "obj")],
            _ => return vec!["It holds nothing but .pyc and .pyo files, which Python writes.".to_owned()],
        };
        let files: Vec<String> = files.into_iter().flatten().collect();
        let verb = if files.len() == 1 { "is" } else { "are" };
        let mut proof = vec![format!("{} {verb} beside it, in {}.", in_words(&files), self.holder())];
        if needs_git && versioned().is_none() {
            proof.push(match self.index.project_root(NodeId(self.top)) {
                Some(root) => format!("{} is a git repository.", self.path(root.0)),
                None => "It is part of a git repository that starts above the scanned folder.".to_owned(),
            });
        }
        if self.rule == RuleId::CargoTarget {
            let mark = if inside.rustc_info { ".rustc_info.json" } else { "CACHEDIR.TAG" };
            proof.push(format!("It holds {mark}, which cargo writes."));
        }
        proof
    }

    fn owner_evidence(&self, owner: &Owner) -> String {
        // The rule the item's place carries, whatever the item itself was given.
        let node = &self.arena.nodes[self.id.0 as usize];
        let folder = if node.dir == NONE { self.arena.nodes[node.parent as usize].dir } else { node.dir };
        let place = self.arena.dirs[folder as usize].ctx.rule;
        match (owner.kind, owner.confirmed) {
            (OwnerKind::Windows, _) => "A Windows location.".to_owned(),
            (OwnerKind::Project, _) => match self.index.project_root(self.id) {
                Some(root) => {
                    let names = self.arena.children(root.0).iter().map(|child| self.arena.name(child.0));
                    let files: Vec<String> = names.filter(|name| is_project_marker(name)).take(NAMED).map(str::to_owned).collect();
                    format!("{} holds {}.", self.path(root.0), in_words(&files))
                }
                None => "Part of a project that starts above the scanned folder.".to_owned(),
            },
            (OwnerKind::Game, false) => "It sits in a games folder.".to_owned(),
            (_, false) => match self.index.claimed_by(self.id) {
                Some(program) => format!("Its name matches the installed program {program}."),
                None => "Named after its folder only; no record confirms it.".to_owned(),
            },
            (OwnerKind::You, _) => "One of your own folders.".to_owned(),
            (OwnerKind::Memoger, _) => "Memoger's holding area.".to_owned(),
            _ if matches!(place, RuleId::InstalledProgram | RuleId::InstalledGame) => {
                "A record on this PC names this folder.".to_owned()
            }
            _ if place == RuleId::PackageCache => "A documented cache location.".to_owned(),
            // The known-locations table names it, no record on this PC does.
            _ => "A location Memoger knows.".to_owned(),
        }
    }
}

/// "a", "a and b", "a, b and c".
fn in_words(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{Tree, aged, dir, file, find, judged_index, link, project, ruled};
    use crate::zone::{Classifier, Owner, OwnerKind, Zone};

    const NOW: i64 = 1_800_000_000_000;

    fn on(i: &Index, path: &str) -> Explanation {
        explain(i, find(i, path)).unwrap()
    }

    fn programs_root(path: &str) -> Zone {
        Zone { child_owner: true, ..ruled(path, RuleId::ProgramsRoot) }
    }

    fn owned(path: &str, rule: RuleId, name: &str, kind: OwnerKind) -> Zone {
        Zone { owner: Some(Owner { name: name.into(), kind, confirmed: true }), ..ruled(path, rule) }
    }

    /// `judged_index` with `links` in `C:\other`.
    fn app_with_links(links: usize) -> Index {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("code", 0), dir("other", 0)]).list(r"C:\code", vec![dir("app", 0)]);
        project(&mut t, r"C:\code\app");
        let name = |n: usize| if n == 0 { "j".to_string() } else { format!("j{n}") };
        t.list(r"C:\other", (0..links).map(|n| link(&name(n), r"C:\code\app\node_modules\x")).collect());
        t.finish(&[])
    }

    #[test]
    fn safe_node_modules_shows_its_proof_and_the_way_back() {
        let i = judged_index(NOW);
        for path in [r"C:\code\app\node_modules", r"C:\code\app\node_modules\x\index.js"] {
            let e = on(&i, path);
            assert_eq!((e.verdict, e.rule), (Verdict::Safe, RuleId::NodeModules));
            assert_eq!(e.proof, [r"package.json and pnpm-lock.yaml are beside it, in C:\code\app."], "{path}");
            let back = e.comes_back.unwrap();
            assert!(back.starts_with(r"`pnpm install` in C:\code\app brings it back."), "{back}");
            assert_eq!(e.cannot_remove, None);
            assert_eq!(e.frees, 100);
            assert_eq!(e.place, None);
        }
        assert_eq!(on(&i, r"C:\media\clip.mp4").comes_back, None);
    }

    #[test]
    fn proof_names_the_files_really_found() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("mono", 0), dir("rust", 0), dir("net", 0), dir("git", 0)]);
        t.list(r"C:\mono", vec![dir(".git", 0), file("package.json", 0, 1), dir("web", 0)]);
        t.list(r"C:\mono\web", vec![file("package.json", 0, 1), file("turbo.json", 0, 1), dir("node_modules", 0), dir(".turbo", 0)]);
        t.list(r"C:\mono\web\node_modules", vec![file("a.js", 0, 1)]).list(r"C:\mono\web\.turbo", vec![file("a.log", 0, 1)]);
        t.list(r"C:\rust", vec![file("Cargo.toml", 0, 1), dir("target", 0)]);
        t.list(r"C:\rust\target", vec![file(".rustc_info.json", 0, 1), file("a.exe", 0, 9)]);
        t.list(r"C:\net", vec![file("App.csproj", 0, 1), dir("obj", 0), dir("bin", 0), dir("__pycache__", 0)]);
        t.list(r"C:\net\obj", vec![file("a.cache", 0, 1)]).list(r"C:\net\bin", vec![file("App.dll", 0, 1)]);
        t.list(r"C:\net\__pycache__", vec![file("m.pyc", 0, 1)]);
        t.list(r"C:\git", vec![dir(".git", 0), file("package.json", 0, 1), dir("node_modules", 0)]);
        t.list(r"C:\git\node_modules", vec![file("a.js", 0, 1)]);
        let i = t.finish(&[]);
        assert_eq!(on(&i, r"C:\mono\web\node_modules").proof, [r"package.json is beside it, in C:\mono\web.", r"C:\mono is a git repository."]);
        assert_eq!(on(&i, r"C:\mono\web\.turbo").proof, [r"package.json and turbo.json are beside it, in C:\mono\web.", r"C:\mono is a git repository."]);
        assert_eq!(on(&i, r"C:\git\node_modules").proof, [r"package.json and .git are beside it, in C:\git."]);
        assert_eq!(on(&i, r"C:\rust\target\a.exe").proof, [r"Cargo.toml is beside it, in C:\rust.", "It holds .rustc_info.json, which cargo writes."]);
        assert_eq!(on(&i, r"C:\net\obj").proof, [r"App.csproj is beside it, in C:\net."]);
        assert_eq!(on(&i, r"C:\net\bin").proof, [r"App.csproj and obj are beside it, in C:\net."]);
        assert_eq!(on(&i, r"C:\net\__pycache__").proof, ["It holds nothing but .pyc and .pyo files, which Python writes."]);
        // No lockfile to say which package manager: no command is made up.
        let back = on(&i, r"C:\git\node_modules").comes_back.unwrap();
        assert!(back.starts_with(r"Your package manager's install command in C:\git brings it back."), "{back}");
    }

    #[test]
    fn a_folder_scanned_alone_says_where_its_proof_was_found() {
        let whole = judged_index(NOW);
        let above = whole.inherited(find(&whole, r"C:\code\app\node_modules")).unwrap();
        let mut alone = Tree::inheriting(r"C:\code\app\node_modules", Classifier::new(vec![]), above);
        alone.list(r"C:\code\app\node_modules", vec![file("a.js", 0, 5)]);
        let i = alone.finish(&[]);
        let e = on(&i, r"C:\code\app\node_modules\a.js");
        assert_eq!(e.proof, [r"An earlier scan found the proof beside it, in C:\code\app."]);
        assert!(e.comes_back.unwrap().starts_with(r"Your package manager's install command in C:\code\app"));
        assert_eq!(e.owner_evidence.as_deref(), Some("Part of a project that starts above the scanned folder."));
    }

    #[test]
    fn keep_says_why_and_where_to_remove_it_properly() {
        let e = on(&judged_index(NOW), r"C:\Windows\notepad.exe");
        assert_eq!(e.verdict, Verdict::Keep);
        assert_eq!(e.place, Some(Place::Storage));
        assert_eq!(e.reason, "Part of Windows. Removing it can stop Windows from starting or updating.");
        assert_eq!(e.cannot_remove.as_ref(), Some(&e.reason));
        assert_eq!(e.proof, [r"C:\Windows is a location Memoger knows."]);
        assert_eq!(e.comes_back, None);
    }

    #[test]
    fn owner_evidence_names_the_record_or_the_file() {
        let i = judged_index(NOW);
        assert_eq!(on(&i, r"C:\code\app\src\main.ts").owner_evidence.as_deref(), Some(r"C:\code\app holds package.json."));
        assert_eq!(on(&i, r"C:\media\clip.mp4").owner_evidence, None);

        let zones = vec![
            programs_root(r"C:\L"),
            owned(r"C:\Prog", RuleId::InstalledProgram, "Prog", OwnerKind::Program),
            owned(r"C:\Browser", RuleId::BrowserProfile, "Browser", OwnerKind::Program),
            owned(r"C:\cache", RuleId::PackageCache, "npm", OwnerKind::ToolCache),
            owned(r"C:\yarn", RuleId::Unverified, "Yarn", OwnerKind::ToolCache),
            owned(r"C:\me", RuleId::YourFiles, "You", OwnerKind::You),
        ];
        let classifier = Classifier::new(zones).with_claims(vec![("Docker Desktop".into(), "Docker Desktop".into())]);
        let mut t = Tree::with_classifier(r"C:\", classifier);
        t.list(r"C:\", ["L", "Prog", "Browser", "cache", "yarn", "me"].map(|name| dir(name, 0)).into());
        t.list(r"C:\L", vec![dir("Docker", 0), dir("Oldie", 0)]);
        let i = t.finish(&[]);
        let evidence = |path: &str| on(&i, path).owner_evidence.unwrap();
        assert_eq!(evidence(r"C:\L\Oldie"), "Named after its folder only; no record confirms it.");
        assert_eq!(evidence(r"C:\L\Docker"), "Its name matches the installed program Docker Desktop.");
        assert_eq!(evidence(r"C:\Prog"), "A record on this PC names this folder.");
        assert_eq!(evidence(r"C:\cache"), "A documented cache location.");
        assert_eq!(evidence(r"C:\me"), "One of your own folders.");
        // Nothing on the PC names these: the table does, and says no more than that.
        assert_eq!(evidence(r"C:\Browser"), "A location Memoger knows.");
        assert_eq!(evidence(r"C:\yarn"), "A location Memoger knows.");
    }

    #[test]
    fn a_downgrade_lists_its_witnesses() {
        let i = app_with_links(1);
        let points = r"C:\other\j points to C:\code\app\node_modules\x.";
        assert_eq!(on(&i, r"C:\code\app\node_modules").proof, [points]);
        assert_eq!(on(&i, r"C:\code\app\node_modules\x\index.js").proof, [points]);

        let mut t = Tree::new(r"C:\", vec![ruled(r"C:\net\bin\tool", RuleId::InstalledProgram), ruled(r"C:\Temp", RuleId::Temp)]);
        t.list(r"C:\", vec![dir("net", 0), dir("locked", 0), dir("Temp", 0)]);
        t.list(r"C:\net", vec![file("App.csproj", 0, 1), dir("obj", 0), dir("bin", 0)]);
        t.list(r"C:\net\bin", vec![dir("tool", 0), file("a.dll", 0, 5)]).list(r"C:\net\obj", vec![dir("refused", 0), file("b", 0, 5)]);
        let old = |e| aged(e, NOW, 30, 30);
        t.list(r"C:\Temp", vec![old(dir("d", 0))]).list(r"C:\Temp\d", vec![old(dir("no", 0))]);
        for path in [r"C:\locked", r"C:\net\obj\refused", r"C:\Temp\d\no"] {
            let id = t.dir_id(path);
            t.builder.mark_unreadable(id);
        }
        let i = t.finish_at(&[], NOW);
        assert_eq!(on(&i, r"C:\net\bin\a.dll").proof, [r"C:\net\bin\tool is not safe to remove."]);
        assert_eq!(on(&i, r"C:\net\obj\b").proof, [r"C:\net\obj\refused could not be read."]);
        assert_eq!(on(&i, r"C:\locked").proof, [r"C:\locked could not be read."]);
        assert_eq!(on(&i, r"C:\Temp\d").proof, [r"C:\Temp\d\no could not be read."]);
    }

    #[test]
    fn links_that_point_at_an_item_are_listed() {
        let e = on(&app_with_links(1), r"C:\code\app");
        assert_eq!(e.links_in, [r"C:\other\j points to C:\code\app\node_modules\x."]);
        assert_eq!(e.links_in_total, 1);
        let e = on(&app_with_links(7), r"C:\code\app");
        assert_eq!((e.links_in.len(), e.links_in_total), (5, 7));
        let e = on(&app_with_links(1), r"C:\other");
        assert_eq!((e.links_in.len(), e.links_in_total), (0, 0));
    }

    #[test]
    fn the_scan_root_a_link_and_an_unread_folder_cannot_be_removed() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![link("j", r"D:\x"), dir("locked", 0), dir("fine", 0)]);
        let id = t.dir_id(r"C:\locked");
        t.builder.mark_unreadable(id);
        let i = t.finish(&[]);
        let why = |path: &str| on(&i, path).cannot_remove;
        assert_eq!(why(r"C:\").as_deref(), Some("This is the folder that was scanned."));
        assert_eq!(why(r"C:\j").as_deref(), Some("A link. Memoger never removes links."));
        assert_eq!(why(r"C:\locked").as_deref(), Some("Windows did not let Memoger read it."));
        assert_eq!(why(r"C:\fine"), None);
        assert!(explain(&i, NodeId(9_999)).is_none());
    }

    #[test]
    fn a_folder_holding_something_that_must_be_kept_cannot_be_removed() {
        // The folder itself is Review, so nothing else would stop it from taking the kept
        // things in it along.
        let zones = vec![programs_root(r"C:\Users\b\AppData\Local"), ruled(r"C:\stuff\games\Quest", RuleId::InstalledGame)];
        let mut t = Tree::new(r"C:\", zones);
        t.list(r"C:\", vec![dir("Users", 0), dir("stuff", 0)]);
        t.list(r"C:\Users", vec![dir("b", 0)]).list(r"C:\Users\b", vec![dir("AppData", 0), dir("notes", 0)]);
        t.list(r"C:\Users\b\AppData", vec![dir("Local", 0)]);
        t.list(r"C:\stuff", vec![dir("games", 0), dir("photos", 0)]);
        t.list(r"C:\stuff\games", vec![dir("Quest", 0)]).list(r"C:\stuff\games\Quest", vec![file("quest.exe", 0, 9)]);
        let i = t.finish(&[]);
        for (folder, kept) in [
            (r"C:\Users\b", r"C:\Users\b\AppData\Local"),
            (r"C:\Users\b\AppData", r"C:\Users\b\AppData\Local"),
            (r"C:\stuff", r"C:\stuff\games\Quest"),
            (r"C:\stuff\games", r"C:\stuff\games\Quest"),
        ] {
            let e = on(&i, folder);
            assert_eq!(e.verdict, Verdict::Review, "{folder}");
            assert_eq!(e.cannot_remove, Some(format!("It holds something that must be kept: {kept}.")), "{folder}");
        }
        assert_eq!(on(&i, r"C:\Users\b\notes").cannot_remove, None);
        assert_eq!(on(&i, r"C:\stuff\photos").cannot_remove, None);
    }

    #[test]
    fn gone_items_cannot_be_removed_again() {
        let mut i = judged_index(NOW);
        let node_modules = find(&i, r"C:\code\app\node_modules");
        i.mark_gone(node_modules);
        assert_eq!(on(&i, r"C:\code\app\node_modules").cannot_remove.as_deref(), Some("Already in the holding area."));
        assert!(on(&i, r"C:\code\app\node_modules\x").cannot_remove.is_some());
        i.mark_back(node_modules);
        assert_eq!(on(&i, r"C:\code\app\node_modules").cannot_remove, None);
    }

    #[test]
    fn shared_content_says_where() {
        let mut t = Tree::new(r"C:\", vec![owned(r"C:\store", RuleId::PackageCache, "pnpm store", OwnerKind::ToolCache)]);
        t.list(r"C:\", vec![dir("store", 0), dir("p1", 0), dir("p2", 0)]).list(r"C:\store", vec![file("f", 7, 100)]);
        for root in [r"C:\p1", r"C:\p2"] {
            t.list(root, vec![file("package.json", 0, 1), file("pnpm-lock.yaml", 0, 1), dir("node_modules", 0)]);
            t.list(&format!(r"{root}\node_modules"), vec![file("f", 7, 100)]);
        }
        let i = t.finish(&[r"C:\store"]);
        let e = on(&i, r"C:\p1\node_modules");
        assert_eq!(e.shared_with[0], SharedPlace { label: "pnpm store".into(), bytes: 100 });
        assert_eq!((e.shared_with.len(), e.shared_partial, e.frees), (2, false, 0));
    }

    /// A drive with one item for every rule in the table, and where each is.
    fn every_rule() -> (Index, Vec<(String, RuleId)>) {
        use RuleId::*;
        let old = |e| aged(e, NOW, 30, 30);
        let mut zones = vec![
            programs_root(r"C:\ProgramsRoot"),
            ruled(r"C:\Temp", Temp),
            ruled(r"C:\net\bin\tool", InstalledProgram),
        ];
        let located = [
            YourFiles, CloudSynced, Unverified, System, RecycleBin, HoldingArea, InstalledProgram, InstalledGame,
            StoreAppData, ToolHome, BrowserProfile, PackageCache, BrowserCache, CrashDumps,
        ];
        zones.extend(located.map(|rule| owned(&format!(r"C:\{rule:?}"), rule, "Some tool", OwnerKind::Program)));
        let classifier = Classifier::new(zones).with_claims(vec![("Docker Desktop".into(), "Docker Desktop".into())]);
        let mut t = Tree::with_classifier(r"C:\", classifier);
        let folders = ["ProgramsRoot", "Temp", "net", "web", "py", "tagged", "linked", "locked", "plain"];
        let mut top: Vec<_> = folders.map(|name| dir(name, 0)).into();
        top.extend(located.map(|rule| dir(&format!("{rule:?}"), 0)));
        top.push(link("j", r"C:\linked\node_modules"));
        t.list(r"C:\", top);
        t.list(r"C:\ProgramsRoot", vec![dir("Docker", 0), dir("Oldie", 0)]);
        t.list(r"C:\Temp", vec![old(file("old.tmp", 0, 1)), aged(file("new.tmp", 0, 1), NOW, 0, 0)]);
        t.list(r"C:\net", vec![file("App.csproj", 0, 1), file("Cargo.toml", 0, 1), dir("obj", 0), dir("bin", 0), dir("target", 0)]);
        t.list(r"C:\net\bin", vec![dir("tool", 0)]).list(r"C:\net\target", vec![file("CACHEDIR.TAG", 0, 43)]);
        for root in ["web", "linked"] {
            let entries = vec![file("package.json", 0, 1), file("yarn.lock", 0, 1), dir("node_modules", 0), dir(".next", 0), dir(".turbo", 0)];
            t.list(&format!(r"C:\{root}"), entries);
        }
        t.list(r"C:\py", vec![file("pyproject.toml", 0, 1), dir("__pycache__", 0)]).list(r"C:\py\__pycache__", vec![file("m.pyc", 0, 1)]);
        t.list(r"C:\tagged", vec![file("CACHEDIR.TAG", 0, 43)]);
        t.tag(r"C:\tagged");
        let locked = t.dir_id(r"C:\locked");
        t.builder.mark_unreadable(locked);
        let i = t.finish_at(&[], NOW);
        let mut items: Vec<(String, RuleId)> = located.map(|rule| (format!(r"C:\{rule:?}"), rule)).into();
        items.extend(
            [
                (r"C:\plain", Default),
                (r"C:\ProgramsRoot\Oldie", Leftover),
                (r"C:\linked\node_modules", LinkedInto),
                (r"C:\net\bin", HoldsUnsafe),
                (r"C:\locked", Unread),
                (r"C:\Temp\new.tmp", Temp),
                (r"C:\j", Link),
                (r"C:\ProgramsRoot", ProgramsRoot),
                (r"C:\ProgramsRoot\Docker", ProgramData),
                (r"C:\web\node_modules", NodeModules),
                (r"C:\net\target", CargoTarget),
                (r"C:\web\.next", NextBuild),
                (r"C:\web\.turbo", TurboCache),
                (r"C:\net\obj", DotnetOutput),
                (r"C:\py\__pycache__", PyCache),
                (r"C:\tagged", CacheDirTag),
                (r"C:\Temp\old.tmp", TempOld),
            ]
            .map(|(path, rule)| (path.to_string(), rule)),
        );
        (i, items)
    }

    #[test]
    fn every_rule_explains_itself_without_a_hole() {
        let (i, items) = every_rule();
        let covered: std::collections::HashSet<RuleId> = items.iter().map(|(_, rule)| *rule).collect();
        assert_eq!(covered.len(), RuleId::ALL.len(), "every rule has an item here");
        for (path, rule) in &items {
            let e = on(&i, path);
            assert_eq!(e.rule, *rule, "{path}");
            let mut texts = vec![e.reason.clone()];
            texts.extend(e.proof.iter().cloned());
            texts.extend(e.comes_back.clone());
            texts.extend(e.owner_evidence.clone());
            texts.extend(e.cannot_remove.clone());
            for text in &texts {
                assert!(!text.is_empty() && !text.contains(['{', '}']), "{path}: {text}");
                assert!(text.ends_with('.'), "{path}: {text}");
                assert!(!text.starts_with(|c: char| c.is_lowercase()) || e.proof.contains(text), "{path}: {text}");
            }
            assert_eq!(e.comes_back.is_some(), e.verdict == Verdict::Safe, "{path}");
            assert_eq!(e.proof.is_empty(), matches!(e.rule, RuleId::Default | RuleId::YourFiles | RuleId::Link), "{path}");
            if e.verdict == Verdict::Keep {
                assert_eq!(e.cannot_remove.as_ref(), Some(&e.reason), "{path}");
            }
        }
    }
}
