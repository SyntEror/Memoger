//! The in-memory index of one scan.
//!
//! Every folder, file and link is one small node in a flat list, so millions fit in memory.
//! `IndexBuilder` takes directory listings in any order (a folder's listing always comes
//! after its parent's), classifies each entry as it arrives and keeps running totals.
//! `finish` settles hard links, so each file's bytes are counted once, and sums every folder.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::category::{Category, file_type_category};
use crate::rules::{RuleId, Verdict};
use crate::winfs::RawEntry;
use crate::zone::{Classifier, Owner, OwnerKind, PROJECT_SKIP_DIRS, SYSTEM_ROOT_FILES, is_project_marker};

/// An item of one scan. Only meaningful together with the scan it came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NodeId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NodeKind {
    Dir,
    File,
    /// A junction, symlink or mount point. Recorded, never walked.
    Link,
}

/// Everything known about one item, for display.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeInfo {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub name: String,
    pub kind: NodeKind,
    /// Space on disk. File: the bytes counted here. Folder: the sum of everything inside.
    pub disk_size: u64,
    pub logical_size: u64,
    /// Folder: files inside it at any depth. File or link: 1.
    pub item_count: u64,
    pub created_ms: i64,
    pub modified_ms: i64,
    pub accessed_ms: i64,
    /// Folder: the category holding the most bytes inside it.
    pub category: Category,
    pub owner: Option<Owner>,
    /// The file has other hard links in this scan, so its bytes are counted at only one of them.
    pub shared: bool,
    /// A folder Windows would not let us list: what is inside is not counted.
    pub unreadable: bool,
    pub link_target: Option<String>,
    /// What Memoger says about removing it. `Index::rule` names the rule behind it.
    pub verdict: Verdict,
    /// What removing this row alone gives back: the bytes whose every hard link is inside it.
    pub frees: u64,
    /// What removing every Safe item inside this row would give back. For a Safe row, its frees.
    pub reclaimable: u64,
    /// Moved to the holding area since the scan.
    pub gone: bool,
}

/// One thing that cost a folder its Safe verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Witness {
    pub path: String,
    /// Where it points, for a link.
    pub target: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub files: u64,
    pub dirs: u64,
    pub disk_bytes: u64,
    pub category_bytes: [u64; Category::COUNT],
    /// The scan root's direct children: name and bytes.
    pub top_level: Vec<(String, u64)>,
}

pub(crate) const NONE: u32 = u32::MAX;
const KIND_DIR: u8 = 0;
const KIND_FILE: u8 = 1;
const KIND_LINK: u8 = 2;
const KIND_MASK: u8 = 0b0011;
const SHARED: u8 = 0b0100;
/// The name is not valid Unicode; the exact one is in `Arena::exact_names`.
const EXACT_NAME: u8 = 0b1000;
/// A folder Windows would not let us list.
const UNREADABLE: u8 = 0b1_0000;
/// A folder holding a CACHEDIR.TAG file with the standard signature.
const CACHE_TAGGED: u8 = 0b10_0000;
/// Moved to the holding area since the scan.
const GONE: u8 = 0b100_0000;

/// One item. Kept at 48 bytes: a scan holds millions.
#[derive(Clone)]
pub(crate) struct Node {
    pub(crate) disk_size: u64,
    pub(crate) logical_size: u64,
    pub(crate) parent: u32,
    name_off: u32,
    /// 0 for none, otherwise 1 + an index into `Arena::owners`.
    pub(crate) owner: u32,
    /// Folder: its index in `Arena::dirs`.
    pub(crate) dir: u32,
    /// Unix seconds.
    pub(crate) created: u32,
    pub(crate) modified: u32,
    pub(crate) accessed: u32,
    name_len: u16,
    flags: u8,
    category: u8,
}

impl Node {
    pub(crate) fn kind(&self) -> NodeKind {
        match self.flags & KIND_MASK {
            KIND_DIR => NodeKind::Dir,
            KIND_FILE => NodeKind::File,
            _ => NodeKind::Link,
        }
    }

    pub(crate) fn category(&self) -> Category {
        Category::ALL[self.category as usize]
    }

    pub(crate) fn is_gone(&self) -> bool {
        self.flags & GONE != 0
    }

    /// The file has other names in this scan.
    pub(crate) fn is_shared(&self) -> bool {
        self.flags & SHARED != 0
    }

    pub(crate) fn is_unreadable(&self) -> bool {
        self.flags & UNREADABLE != 0
    }

    pub(crate) fn is_cache_tagged(&self) -> bool {
        self.flags & CACHE_TAGGED != 0
    }
}

/// What a scan knew about one of its folders, for a later scan of that folder alone. The
/// folders above it (and the project files in them) are out of that scan's sight.
#[derive(Debug, Clone)]
pub struct Inherited {
    category: Option<Category>,
    owner: Option<Owner>,
    detect_projects: bool,
    child_owner: bool,
    zone_root: bool,
    tool_homes: bool,
    in_repo: bool,
    /// The rule the folder hands down to what is inside it.
    rule: RuleId,
    /// The rule the folder was given itself.
    own: RuleId,
    /// In a Temp folder: it is part of something that is still in use.
    in_use: bool,
    /// The installed program whose name claimed the folder's owner.
    claimed_by: Option<String>,
    created_ms: i64,
    modified_ms: i64,
    /// Every link outside the folder that points into it, except those the scan found to be
    /// between two build-output folders of one project.
    links: Vec<Witness>,
}

/// What a folder passes down to the things inside it.
#[derive(Clone, Copy)]
pub(crate) struct Ctx {
    /// `None`: files here are categorized by their type.
    category: Option<Category>,
    owner: u32,
    /// Which of the scan root's children this folder sits under.
    top: u32,
    /// A folder here that holds a project marker becomes a project.
    pub(crate) detect_projects: bool,
    /// Each folder directly inside is its own program (or game), by name.
    child_owner: bool,
    /// This folder is itself a known location, so it is never a project.
    pub(crate) zone_root: bool,
    /// A folder directly inside whose name starts with a dot is a tool's own folder.
    tool_homes: bool,
    /// Inside a repository (a project with `.git`): a project file further down marks a part
    /// of it, not a project of its own.
    pub(crate) in_repo: bool,
    /// The rule a known location gives what is inside it. `verdict::judge` starts from it.
    pub(crate) rule: RuleId,
}

pub(crate) struct Dir {
    children: Vec<NodeId>,
    /// Filled in by `finish`.
    category_bytes: [u64; Category::COUNT],
    item_count: u64,
    /// Filled in by `frees::sum_up`: see `NodeInfo::frees` and `NodeInfo::reclaimable`.
    pub(crate) frees: u64,
    pub(crate) reclaimable: u64,
    /// The first thing inside, at any depth, that must be kept, or `NONE`. Filled in by
    /// `verdict::judge`.
    pub(crate) kept: u32,
    pub(crate) ctx: Ctx,
}

/// The names of every file that has more than one in this scan.
#[derive(Default)]
pub(crate) struct Shared {
    /// Every name, one file after another, each file's names in id order.
    names: Vec<u32>,
    /// Per file: where its names start in `names`, and the lowest folder that holds them all.
    files: Vec<(u32, u32)>,
    /// (a name, its file), in name order.
    by_name: Vec<(u32, u32)>,
}

impl Shared {
    /// How many files have more than one name.
    pub(crate) fn len(&self) -> usize {
        self.files.len()
    }

    pub(crate) fn names(&self, file: usize) -> &[u32] {
        let end = self.files.get(file + 1).map_or(self.names.len(), |next| next.0 as usize);
        &self.names[self.files[file].0 as usize..end]
    }

    pub(crate) fn lowest_folder(&self, file: usize) -> u32 {
        self.files[file].1
    }

    /// Which shared file a name belongs to.
    pub(crate) fn file_of(&self, name: u32) -> Option<usize> {
        let at = self.by_name.binary_search_by_key(&name, |(name, _)| *name).ok()?;
        Some(self.by_name[at].1 as usize)
    }
}

pub(crate) struct Arena {
    pub(crate) root_path: PathBuf,
    pub(crate) nodes: Vec<Node>,
    pub(crate) dirs: Vec<Dir>,
    /// Every name, back to back.
    names: String,
    exact_names: HashMap<u32, OsString>,
    /// Each link and where it points, in id order.
    pub(crate) link_targets: Vec<(u32, String)>,
    /// Links outside this scan that point into it: an earlier scan of more of the drive saw them.
    pub(crate) outside_links: Vec<Witness>,
    /// Links that point from one build-output folder of a project into another of the same
    /// project, in id order: they cost no folder its verdict. Filled in by `verdict::judge`.
    pub(crate) excused_links: Vec<u32>,
    pub(crate) owners: Vec<Owner>,
    pub(crate) unreadable: Vec<u32>,
    /// Each project's owner and the folder it starts at, in owner order. A project is its own
    /// owner even when another has the same name; `finish` tells those apart.
    project_roots: Vec<(u32, u32)>,
    /// The installed program whose name claimed an owner that is known by name only.
    claims: HashMap<u32, String>,
    /// One `RuleId` per item, filled in by `verdict::judge`.
    pub(crate) rules: Vec<u8>,
    /// A scan of one folder of an earlier scan: the Safe rule that scan gave the folder, on
    /// proof that sat beside it, out of this scan's sight.
    pub(crate) root_rule: Option<RuleId>,
    /// The scan starts inside something in a Temp folder that an earlier scan found in use.
    pub(crate) root_in_use: bool,
    /// `link_targets` the other way round. Filled in by `verdict::links_into`.
    pub(crate) links_by_target: std::sync::OnceLock<Vec<(String, u32)>>,
    /// What cost a folder its Safe verdict, by that folder.
    pub(crate) witnesses: HashMap<u32, Vec<Witness>>,
    pub(crate) shared: Shared,
}

impl Arena {
    pub(crate) fn name(&self, id: u32) -> &str {
        let node = &self.nodes[id as usize];
        let start = node.name_off as usize;
        &self.names[start..start + node.name_len as usize]
    }

    /// The exact path, also for names that are not valid Unicode.
    pub(crate) fn path(&self, id: u32) -> PathBuf {
        let mut chain = Vec::new();
        let mut at = id;
        while self.nodes[at as usize].parent != NONE {
            chain.push(at);
            at = self.nodes[at as usize].parent;
        }
        let mut path = self.root_path.clone();
        for &id in chain.iter().rev() {
            match self.exact_names.get(&id) {
                Some(exact) if self.nodes[id as usize].flags & EXACT_NAME != 0 => path.push(exact),
                _ => path.push(self.name(id)),
            }
        }
        path
    }

    /// What removing this item alone gives back.
    pub(crate) fn frees(&self, id: u32) -> u64 {
        let node = &self.nodes[id as usize];
        match node.kind() {
            NodeKind::Dir => self.dirs[node.dir as usize].frees,
            // Its other names keep a shared file on the disk.
            NodeKind::File if !node.is_shared() => node.disk_size,
            _ => 0,
        }
    }

    fn link_target(&self, id: u32) -> Option<&str> {
        let at = self.link_targets.binary_search_by_key(&id, |(link, _)| *link).ok()?;
        Some(&self.link_targets[at].1)
    }

    pub(crate) fn children(&self, id: u32) -> &[NodeId] {
        match self.nodes.get(id as usize) {
            Some(node) if node.dir != NONE => &self.dirs[node.dir as usize].children,
            _ => &[],
        }
    }

    /// The folder at `path`, if this scan holds it. Letter case is ignored.
    fn resolve(&self, path: &Path) -> Option<u32> {
        let lower = |p: &Path| p.to_string_lossy().to_lowercase();
        let (root, target) = (lower(&self.root_path), lower(path));
        let rest = target.strip_prefix(root.trim_end_matches('\\'))?;
        if !rest.is_empty() && !rest.starts_with('\\') {
            return None; // the root only matched the start of a longer name
        }
        let mut at = 0u32;
        for part in rest.split('\\').filter(|part| !part.is_empty()) {
            at = self.children(at).iter().find(|c| self.name(c.0).to_lowercase() == part)?.0;
        }
        Some(at)
    }

    pub(crate) fn is_under(&self, id: u32, folders: &[u32]) -> bool {
        let mut at = self.nodes[id as usize].parent;
        while at != NONE {
            if folders.contains(&at) {
                return true;
            }
            at = self.nodes[at as usize].parent;
        }
        false
    }
}

pub struct IndexBuilder {
    arena: Arena,
    classifier: Classifier,
    owner_ids: HashMap<Owner, u32>,
    /// The first name seen for each file id.
    // ponytail: one map entry per file, about 200 MB at five million files; keep only ids seen twice if memory matters
    first_name: HashMap<u64, u32>,
    /// Every further name of a file already seen: a hard link.
    later_names: Vec<(u64, u32)>,
    files: u64,
    dirs: u64,
    disk_bytes: u64,
    category_bytes: [u64; Category::COUNT],
    /// Running bytes under each of the root's children.
    top_bytes: Vec<u64>,
}

impl IndexBuilder {
    pub fn new(root: PathBuf, classifier: Classifier) -> Self {
        let mut builder = Self::empty(root.clone(), classifier);
        // What the folders above the root say about it, from the drive down.
        let mut ctx = Ctx {
            category: None,
            owner: 0,
            top: NONE,
            detect_projects: true,
            child_owner: false,
            zone_root: false,
            tool_homes: false,
            in_repo: false,
            rule: RuleId::Default,
        };
        let above: Vec<&Path> = root.ancestors().collect();
        for path in above.into_iter().rev() {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            ctx = builder.enter(ctx, path, &name);
        }
        builder.push_root(ctx, 0, 0);
        builder
    }

    /// Starts a scan of one folder of an earlier scan with what that scan knew about it: a
    /// scan of the folder alone cannot see the project files in the folders above.
    pub fn inheriting(root: PathBuf, classifier: Classifier, above: Inherited) -> Self {
        let mut builder = Self::empty(root, classifier);
        let owner = above.owner.map_or(0, |owner| builder.intern(owner));
        if let Some(program) = above.claimed_by {
            builder.arena.claims.insert(owner, program);
        }
        // `TempOld` is not taken over: it is judged again from the dates.
        let proven = above.own.verdict() == Verdict::Safe && above.own != RuleId::TempOld;
        builder.arena.root_rule = proven.then_some(above.own);
        builder.arena.root_in_use = above.in_use;
        builder.arena.outside_links = above.links;
        let ctx = Ctx {
            category: above.category,
            owner,
            top: NONE,
            detect_projects: above.detect_projects,
            child_owner: above.child_owner,
            zone_root: above.zone_root,
            tool_homes: above.tool_homes,
            in_repo: above.in_repo,
            rule: above.rule,
        };
        builder.push_root(ctx, above.created_ms, above.modified_ms);
        builder
    }

    fn empty(root: PathBuf, classifier: Classifier) -> Self {
        IndexBuilder {
            arena: Arena {
                root_path: root,
                nodes: Vec::new(),
                dirs: Vec::new(),
                names: String::new(),
                exact_names: HashMap::new(),
                link_targets: Vec::new(),
                outside_links: Vec::new(),
                excused_links: Vec::new(),
                owners: Vec::new(),
                unreadable: Vec::new(),
                project_roots: Vec::new(),
                claims: HashMap::new(),
                rules: Vec::new(),
                root_rule: None,
                root_in_use: false,
                links_by_target: Default::default(),
                witnesses: HashMap::new(),
                shared: Shared::default(),
            },
            classifier,
            owner_ids: HashMap::new(),
            first_name: HashMap::new(),
            later_names: Vec::new(),
            files: 0,
            dirs: 0,
            disk_bytes: 0,
            category_bytes: [0; Category::COUNT],
            top_bytes: Vec::new(),
        }
    }

    /// The dates are zero when nothing told us them: nobody listed the folder above the root.
    fn push_root(&mut self, ctx: Ctx, created_ms: i64, modified_ms: i64) {
        let blank = RawEntry {
            name: OsString::new(),
            attributes: 0,
            reparse_tag: 0,
            logical_size: 0,
            disk_size: 0,
            created_ms,
            modified_ms,
            accessed_ms: 0,
            file_id: 0,
            link_target: None,
        };
        let root = self.arena.root_path.clone();
        self.push_node(NONE, root.as_os_str(), KIND_DIR, ctx.category.unwrap_or(Category::Other), ctx.owner, &blank);
        self.push_dir(0, ctx);
    }

    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    /// Adds one directory's entries. Returns the child directories to walk next.
    /// Links are recorded and not returned.
    pub fn add_listing(&mut self, dir: NodeId, entries: Vec<RawEntry>) -> Vec<(NodeId, PathBuf)> {
        let dir_path = self.arena.path(dir.0);
        let dir_index = self.arena.nodes[dir.0 as usize].dir as usize;
        let at_drive_root = dir_path.parent().is_none();
        let is_root = dir.0 == 0;

        let mut ctx = self.arena.dirs[dir_index].ctx;
        // The nearest folder with a project file is the project. Inside a repository a project
        // file marks a part of it (a package, a crate), so the repository keeps the name; only
        // another repository starts a new project there.
        let holds = |test: &dyn Fn(&str) -> bool| entries.iter().any(|e| e.name.to_str().is_some_and(test));
        let has_git = holds(&|name| name.eq_ignore_ascii_case(".git"));
        let starts_project = has_git || (!ctx.in_repo && holds(&|name| is_project_marker(name)));
        if ctx.detect_projects && !ctx.zone_root && !at_drive_root && starts_project {
            let name = dir_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            self.arena.owners.push(Owner { name, kind: OwnerKind::Project, confirmed: true });
            ctx.owner = self.arena.owners.len() as u32;
            self.arena.project_roots.push((ctx.owner, dir.0));
            ctx.category = Some(Category::Development);
            ctx.in_repo = has_git;
            self.arena.dirs[dir_index].ctx = ctx;
            let node = &mut self.arena.nodes[dir.0 as usize];
            node.owner = ctx.owner;
            node.category = Category::Development as u8;
        }

        let mut walk = Vec::new();
        let mut children = Vec::with_capacity(entries.len());
        for entry in entries {
            let top = if is_root {
                self.top_bytes.push(0);
                (self.top_bytes.len() - 1) as u32
            } else {
                ctx.top
            };
            let id = if entry.is_link() {
                let id = self.push_node(
                    dir.0,
                    &entry.name,
                    KIND_LINK,
                    ctx.category.unwrap_or(Category::Other),
                    ctx.owner,
                    &entry,
                );
                if let Some(target) = &entry.link_target {
                    self.arena.link_targets.push((id, target.to_string_lossy().into_owned()));
                }
                id
            } else if entry.is_dir() {
                let path = dir_path.join(&entry.name);
                let mut child = self.enter(ctx, &path, &entry.name.to_string_lossy());
                child.top = top;
                let id = self.push_node(
                    dir.0,
                    &entry.name,
                    KIND_DIR,
                    child.category.unwrap_or(Category::Other),
                    child.owner,
                    &entry,
                );
                self.push_dir(id, child);
                self.dirs += 1;
                walk.push((NodeId(id), path));
                id
            } else {
                let name = entry.name.to_string_lossy();
                let (category, owner) = if at_drive_root && SYSTEM_ROOT_FILES.iter().any(|s| s.eq_ignore_ascii_case(&name)) {
                    let windows = Owner { name: "Windows".into(), kind: OwnerKind::Windows, confirmed: true };
                    (Category::System, self.intern(windows))
                } else {
                    (ctx.category.unwrap_or_else(|| file_type_category(&name)), ctx.owner)
                };
                let id = self.push_node(dir.0, &entry.name, KIND_FILE, category, owner, &entry);
                // A file id of zero means the file system gave none.
                let counted = if entry.file_id == 0 {
                    entry.disk_size
                } else {
                    match self.first_name.entry(entry.file_id) {
                        Entry::Vacant(slot) => {
                            slot.insert(id);
                            entry.disk_size
                        }
                        Entry::Occupied(_) => {
                            self.later_names.push((entry.file_id, id));
                            0
                        }
                    }
                };
                self.files += 1;
                self.disk_bytes += counted;
                self.category_bytes[category.index()] += counted;
                self.top_bytes[top as usize] += counted;
                id
            };
            children.push(NodeId(id));
        }
        self.arena.dirs[dir_index].children = children;
        walk
    }

    /// Records a folder Windows would not let us list. Its contents count as unaccounted.
    pub fn mark_unreadable(&mut self, dir: NodeId) {
        self.arena.nodes[dir.0 as usize].flags |= UNREADABLE;
        self.arena.unreadable.push(dir.0);
    }

    /// Records that a folder holds a CACHEDIR.TAG file with the standard signature: the
    /// program that made the folder says it is a cache.
    pub fn mark_cache_tagged(&mut self, dir: NodeId) {
        self.arena.nodes[dir.0 as usize].flags |= CACHE_TAGGED;
    }

    /// Totals so far. A file with several hard links is counted at the first name seen.
    pub fn totals(&self) -> Totals {
        Totals {
            files: self.files,
            dirs: self.dirs,
            disk_bytes: self.disk_bytes,
            category_bytes: self.category_bytes,
            top_level: self
                .arena
                .children(0)
                .iter()
                .zip(&self.top_bytes)
                .map(|(child, bytes)| (self.arena.name(child.0).to_owned(), *bytes))
                .collect(),
        }
    }

    /// Settles hard links, sums every folder and gives every item its verdict, as of `now_ms`.
    ///
    /// A file with several names has its bytes at exactly one of them, chosen the same way
    /// on every scan: a name under one of `shared_stores` first, otherwise the first path in
    /// alphabetical order. The bytes are the largest size any of the names reported, because
    /// Windows only refreshes the listing of the name a file was last written through.
    pub fn finish(mut self, shared_stores: &[PathBuf], now_ms: i64) -> Index {
        let mut groups: HashMap<u64, Vec<u32>> = HashMap::new();
        for &(file_id, node) in &self.later_names {
            groups.entry(file_id).or_insert_with(|| vec![self.first_name[&file_id]]).push(node);
        }
        let stores: Vec<u32> = shared_stores.iter().filter_map(|s| self.arena.resolve(s)).collect();
        for names in groups.values() {
            let bytes = names.iter().map(|&n| self.arena.nodes[n as usize].disk_size).max().unwrap_or(0);
            let in_store: Vec<u32> =
                names.iter().copied().filter(|&n| !stores.is_empty() && self.arena.is_under(n, &stores)).collect();
            let candidates = if in_store.is_empty() { names } else { &in_store };
            let winner = if candidates.len() == 1 {
                candidates[0]
            } else {
                *candidates
                    .iter()
                    .min_by_key(|&&n| {
                        let path = self.arena.path(n).to_string_lossy().into_owned();
                        (path.to_lowercase(), path)
                    })
                    .expect("a hard-link group has at least two names")
            };
            for &n in names {
                let node = &mut self.arena.nodes[n as usize];
                node.flags |= SHARED;
                node.disk_size = if n == winner { bytes } else { 0 };
            }
        }
        // The names stay: what removing a row frees depends on where the other names are.
        let mut files: Vec<Vec<u32>> = groups.into_values().collect();
        files.iter_mut().for_each(|names| names.sort_unstable());
        files.sort_unstable_by_key(|names| names[0]);
        let shared = &mut self.arena.shared;
        for (file, names) in files.iter().enumerate() {
            // A parent's id is lower than its children's, so of two items the one with the
            // higher id steps up until they meet.
            let mut folder = names[0];
            for &name in names {
                let mut other = name;
                while folder != other {
                    let higher = if folder > other { &mut folder } else { &mut other };
                    *higher = self.arena.nodes[*higher as usize].parent;
                }
            }
            shared.files.push((shared.names.len() as u32, folder));
            shared.by_name.extend(names.iter().map(|&name| (name, file as u32)));
            shared.names.extend(names);
        }
        shared.by_name.sort_unstable();

        // Two projects can have the same folder name, and a project can be named like a
        // program. Each such project says which folder it sits in, so no two owners are one.
        let lower = |owner: &Owner| owner.name.to_lowercase();
        let mut uses: HashMap<String, u32> = HashMap::new();
        for owner in &self.arena.owners {
            *uses.entry(lower(owner)).or_default() += 1;
        }
        let renamed: Vec<(u32, String, String)> = self
            .arena
            .project_roots
            .iter()
            .filter(|(owner, _)| uses[&lower(&self.arena.owners[*owner as usize - 1])] > 1)
            .map(|&(owner, node)| {
                let name = &self.arena.owners[owner as usize - 1].name;
                let parent = self.arena.path(node).parent().map(Path::to_path_buf).unwrap_or_default();
                let folder = parent.file_name().unwrap_or(parent.as_os_str()).to_string_lossy().into_owned();
                (owner, format!("{name} ({folder})"), format!("{name} ({})", parent.display()))
            })
            .collect();
        let mut short_uses: HashMap<String, u32> = HashMap::new();
        for (_, short, _) in &renamed {
            *short_uses.entry(short.to_lowercase()).or_default() += 1;
        }
        for (owner, short, full) in renamed {
            // The folder's name is enough unless two of them share that as well.
            let unique = short_uses[&short.to_lowercase()] == 1;
            self.arena.owners[owner as usize - 1].name = if unique { short } else { full };
        }

        // Children always have higher ids than their parent, so one pass from the end sees
        // every folder after everything inside it.
        for id in (0..self.arena.nodes.len()).rev() {
            let node = &self.arena.nodes[id];
            let (kind, parent, logical, category) = (node.kind(), node.parent, node.logical_size, node.category);
            let opened = node.accessed;
            if parent != NONE && kind != NodeKind::Link {
                // A folder was last opened when the newest file inside it was.
                let above = &mut self.arena.nodes[parent as usize];
                above.accessed = above.accessed.max(opened);
            }
            let node = &self.arena.nodes[id];
            match kind {
                NodeKind::Link => {}
                NodeKind::File => {
                    let bytes = node.disk_size;
                    let parent_dir = &mut self.arena.dirs[self.arena.nodes[parent as usize].dir as usize];
                    parent_dir.category_bytes[category as usize] += bytes;
                    parent_dir.item_count += 1;
                    self.arena.nodes[parent as usize].logical_size += logical;
                }
                NodeKind::Dir => {
                    let dir = &self.arena.dirs[node.dir as usize];
                    let (by_category, items) = (dir.category_bytes, dir.item_count);
                    let total: u64 = by_category.iter().sum();
                    let node = &mut self.arena.nodes[id];
                    node.disk_size = total;
                    if total > 0 {
                        // The first category with the most bytes.
                        let most = by_category.iter().max().copied().unwrap_or(0);
                        node.category = by_category.iter().position(|b| *b == most).unwrap_or(0) as u8;
                    }
                    if parent != NONE {
                        let parent_dir = &mut self.arena.dirs[self.arena.nodes[parent as usize].dir as usize];
                        for (sum, bytes) in parent_dir.category_bytes.iter_mut().zip(by_category) {
                            *sum += bytes;
                        }
                        parent_dir.item_count += items;
                        self.arena.nodes[parent as usize].logical_size += logical;
                    }
                }
            }
        }

        crate::verdict::judge(&mut self.arena, (now_ms / 1000).clamp(0, u32::MAX as i64) as u32);
        crate::frees::sum_up(&mut self.arena);

        let totals = Totals {
            files: self.files,
            dirs: self.dirs,
            disk_bytes: self.arena.nodes[0].disk_size,
            category_bytes: self.arena.dirs[0].category_bytes,
            top_level: self
                .arena
                .children(0)
                .iter()
                .map(|c| (self.arena.name(c.0).to_owned(), self.arena.nodes[c.0 as usize].disk_size))
                .collect(),
        };
        Index { arena: self.arena, totals, times_marked: 0 }
    }

    /// What `path` (a folder named `name`, inside a folder with `parent`) passes down.
    fn enter(&mut self, parent: Ctx, path: &Path, name: &str) -> Ctx {
        let zone =
            self.classifier.zone_at(path).map(|z| (z.category, z.owner.clone(), z.child_owner, z.tool_homes, z.rule));
        match zone {
            Some((category, owner, child_owner, tool_homes, rule)) => Ctx {
                category,
                owner: owner.map_or(0, |o| self.intern(o)),
                top: parent.top,
                detect_projects: category.is_none(),
                child_owner,
                zone_root: true,
                tool_homes,
                in_repo: false,
                rule,
            },
            None => {
                // `.bun`, `.vscode`: a tool's own folder, whatever project files it holds.
                let tool_home = parent.tool_homes && name.starts_with('.');
                let owner = if parent.child_owner || tool_home {
                    // By name only: a folder in a games library is a game, any other a program.
                    let kind = if parent.category == Some(Category::Games) { OwnerKind::Game } else { OwnerKind::Program };
                    self.intern(Owner { name: name.to_owned(), kind, confirmed: false })
                } else {
                    parent.owner
                };
                // A folder directly in a folder of programs' data belongs to the installed
                // program whose name matches it, or to nobody Memoger knows.
                let rule = if parent.child_owner && parent.rule == RuleId::ProgramsRoot {
                    match self.classifier.claimed_by(name).map(str::to_owned) {
                        Some(program) => {
                            self.arena.claims.insert(owner, program);
                            RuleId::ProgramData
                        }
                        None => RuleId::Leftover,
                    }
                } else {
                    parent.rule
                };
                Ctx {
                    category: parent.category,
                    owner,
                    top: parent.top,
                    detect_projects: parent.detect_projects
                        && !tool_home
                        && !PROJECT_SKIP_DIRS.iter().any(|s| s.eq_ignore_ascii_case(name)),
                    child_owner: false,
                    zone_root: false,
                    tool_homes: false,
                    in_repo: parent.in_repo,
                    rule,
                }
            }
        }
    }

    fn intern(&mut self, owner: Owner) -> u32 {
        if let Some(&id) = self.owner_ids.get(&owner) {
            return id;
        }
        self.arena.owners.push(owner.clone());
        let id = self.arena.owners.len() as u32;
        self.owner_ids.insert(owner, id);
        id
    }

    fn push_node(&mut self, parent: u32, name: &OsStr, kind: u8, category: Category, owner: u32, entry: &RawEntry) -> u32 {
        // ponytail: u32 ids and name offsets cap one scan at four billion items and 4 GB of
        // names; widen both if a drive ever gets there
        let id = u32::try_from(self.arena.nodes.len()).expect("more than four billion items in one scan");
        let name_off = u32::try_from(self.arena.names.len()).expect("more than 4 GB of names in one scan");
        let mut flags = kind;
        match name.to_str() {
            Some(name) => self.arena.names.push_str(name),
            None => {
                self.arena.names.push_str(&name.to_string_lossy());
                self.arena.exact_names.insert(id, name.to_owned());
                flags |= EXACT_NAME;
            }
        }
        let seconds = |ms: i64| (ms / 1000).clamp(0, u32::MAX as i64) as u32;
        let is_file = kind == KIND_FILE;
        self.arena.nodes.push(Node {
            disk_size: if is_file { entry.disk_size } else { 0 },
            logical_size: if is_file { entry.logical_size } else { 0 },
            parent,
            name_off,
            owner,
            dir: NONE,
            created: seconds(entry.created_ms),
            modified: seconds(entry.modified_ms),
            // Listing a folder makes Windows stamp it as opened now; `finish` gives it the date
            // of the newest file inside instead.
            accessed: if kind == KIND_DIR { 0 } else { seconds(entry.accessed_ms) },
            name_len: (self.arena.names.len() - name_off as usize) as u16,
            flags,
            category: category as u8,
        });
        id
    }

    fn push_dir(&mut self, node: u32, ctx: Ctx) {
        self.arena.nodes[node as usize].dir = self.arena.dirs.len() as u32;
        let (children, category_bytes) = (Vec::new(), [0; Category::COUNT]);
        self.arena.dirs.push(Dir { children, category_bytes, item_count: 0, frees: 0, reclaimable: 0, kept: NONE, ctx });
    }
}

/// A finished scan. Only the marks on items that were moved away since can change: every
/// size and total stays as the scan found it.
pub struct Index {
    arena: Arena,
    totals: Totals,
    /// How often the marks have changed.
    times_marked: u32,
}

impl Index {
    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    /// The number of items, folders and links included.
    pub fn len(&self) -> usize {
        self.arena.nodes.len()
    }

    pub fn info(&self, id: NodeId) -> Option<NodeInfo> {
        let node = self.arena.nodes.get(id.0 as usize)?;
        Some(NodeInfo {
            id,
            parent: (node.parent != NONE).then_some(NodeId(node.parent)),
            name: self.arena.name(id.0).to_owned(),
            kind: node.kind(),
            disk_size: node.disk_size,
            logical_size: node.logical_size,
            item_count: if node.dir != NONE { self.arena.dirs[node.dir as usize].item_count } else { 1 },
            created_ms: node.created as i64 * 1000,
            modified_ms: node.modified as i64 * 1000,
            accessed_ms: node.accessed as i64 * 1000,
            category: node.category(),
            owner: self.owner(node).cloned(),
            shared: node.flags & SHARED != 0,
            unreadable: node.flags & UNREADABLE != 0,
            link_target: self.arena.link_target(id.0).map(str::to_owned),
            verdict: self.verdict(id.0),
            frees: self.arena.frees(id.0),
            reclaimable: self.reclaimable(id),
            gone: node.is_gone(),
        })
    }

    /// The item was moved to the holding area, and everything in it: queries leave it out.
    pub fn mark_gone(&mut self, id: NodeId) {
        self.mark(id, true);
    }

    /// The item was put back.
    pub fn mark_back(&mut self, id: NodeId) {
        self.mark(id, false);
    }

    fn mark(&mut self, id: NodeId, gone: bool) {
        if id.0 as usize >= self.arena.nodes.len() {
            return;
        }
        let mut walk = vec![id];
        while let Some(at) = walk.pop() {
            let flags = &mut self.arena.nodes[at.0 as usize].flags;
            *flags = if gone { *flags | GONE } else { *flags & !GONE };
            walk.extend_from_slice(self.arena.children(at.0));
        }
        self.times_marked += 1;
    }

    /// Every other name of the same file in this scan. Empty when the file is not shared.
    pub fn other_names(&self, id: NodeId) -> Vec<NodeId> {
        let Some(file) = self.arena.shared.file_of(id.0) else { return Vec::new() };
        self.arena.shared.names(file).iter().filter(|&&name| name != id.0).map(|&name| NodeId(name)).collect()
    }

    /// The rule that decided this item's verdict.
    pub fn rule(&self, id: NodeId) -> Option<RuleId> {
        self.arena.rules.get(id.0 as usize).map(|&rule| RuleId::from_u8(rule))
    }

    /// The installed program whose name matched this item's owner, when the owner is by name only.
    pub fn claimed_by(&self, id: NodeId) -> Option<&str> {
        let node = self.arena.nodes.get(id.0 as usize)?;
        self.arena.claims.get(&node.owner).map(String::as_str)
    }

    /// The folder whose own project file or `.git` makes this item's project. `None` when the
    /// item is in no project, or the project starts above this scan's root.
    pub fn project_root(&self, id: NodeId) -> Option<NodeId> {
        let owner = self.arena.nodes.get(id.0 as usize)?.owner;
        let roots = &self.arena.project_roots;
        roots.binary_search_by_key(&owner, |root| root.0).ok().map(|at| NodeId(roots[at].1))
    }

    /// The links outside this item that point at it or into it: at most `limit` of them, and
    /// how many there are in all. Includes the ones an earlier scan handed down.
    pub fn links_into(&self, id: NodeId, limit: usize) -> (Vec<Witness>, usize) {
        let (here, earlier) = crate::verdict::links_into(&self.arena, id.0);
        let all = here.len() + earlier.len();
        let listed = here.iter().map(|&link| self.witness(link)).chain(earlier.into_iter().cloned());
        (listed.take(limit).collect(), all)
    }

    /// A link of this scan, as something to show.
    fn witness(&self, link: u32) -> Witness {
        let path = self.arena.path(link).to_string_lossy().into_owned();
        Witness { path, target: self.arena.link_target(link).map(str::to_owned) }
    }

    /// What cost the folder around this item its Safe verdict. At most five.
    pub fn witnesses(&self, id: NodeId) -> &[Witness] {
        let mut at = id.0;
        while let Some(node) = self.arena.nodes.get(at as usize) {
            if let Some(found) = self.arena.witnesses.get(&at) {
                return found;
            }
            // Only an item that lost its own Safe verdict has a folder above that says why.
            let rule = RuleId::from_u8(self.arena.rules[at as usize]);
            if !matches!(rule, RuleId::HoldsUnsafe | RuleId::Unread | RuleId::LinkedInto) {
                break;
            }
            at = node.parent;
        }
        &[]
    }

    /// What a folder of this scan passes on to a scan of that folder alone.
    pub fn inherited(&self, id: NodeId) -> Option<Inherited> {
        let node = self.arena.nodes.get(id.0 as usize)?;
        let ctx = self.arena.dirs.get(node.dir as usize)?.ctx;
        let (here, earlier) = crate::verdict::links_into(&self.arena, id.0);
        let counted = here.iter().filter(|link| self.arena.excused_links.binary_search(link).is_err());
        let links = counted.map(|&link| self.witness(link)).chain(earlier.into_iter().cloned()).collect();
        Some(Inherited {
            category: ctx.category,
            owner: ctx.owner.checked_sub(1).map(|i| self.arena.owners[i as usize].clone()),
            detect_projects: ctx.detect_projects,
            child_owner: ctx.child_owner,
            zone_root: ctx.zone_root,
            tool_homes: ctx.tool_homes,
            in_repo: ctx.in_repo,
            rule: ctx.rule,
            own: RuleId::from_u8(self.arena.rules[id.0 as usize]),
            in_use: crate::verdict::in_use_around(&self.arena, id.0),
            claimed_by: self.arena.claims.get(&ctx.owner).cloned(),
            created_ms: node.created as i64 * 1000,
            modified_ms: node.modified as i64 * 1000,
            links,
        })
    }

    /// The real path, exact even when the name is not valid Unicode.
    pub fn path(&self, id: NodeId) -> Option<PathBuf> {
        ((id.0 as usize) < self.arena.nodes.len()).then(|| self.arena.path(id.0))
    }

    /// A folder's direct children. Empty for a file, a link or an unknown id.
    pub fn children(&self, id: NodeId) -> &[NodeId] {
        self.arena.children(id.0)
    }

    /// Bytes per category inside a folder. For a file, its own bytes in its own category.
    pub fn category_bytes(&self, id: NodeId) -> [u64; Category::COUNT] {
        let mut bytes = [0; Category::COUNT];
        if let Some(node) = self.arena.nodes.get(id.0 as usize) {
            if node.dir != NONE {
                bytes = self.arena.dirs[node.dir as usize].category_bytes;
            } else {
                bytes[node.category as usize] = node.disk_size;
            }
        }
        bytes
    }

    pub fn totals(&self) -> Totals {
        self.totals.clone()
    }

    /// Folders Windows would not let us list.
    pub fn unreadable(&self) -> Vec<PathBuf> {
        self.arena.unreadable.iter().map(|&id| self.arena.path(id)).collect()
    }

    /// Every file, in scan order.
    pub fn files(&self) -> impl Iterator<Item = NodeId> + '_ {
        (0..self.arena.nodes.len() as u32).filter(|&id| self.arena.nodes[id as usize].kind() == NodeKind::File).map(NodeId)
    }

    fn owner(&self, node: &Node) -> Option<&Owner> {
        node.owner.checked_sub(1).map(|i| &self.arena.owners[i as usize])
    }

    // What the query engine reads directly, without building a `NodeInfo` per item.

    pub(crate) fn arena(&self) -> &Arena {
        &self.arena
    }

    pub(crate) fn nodes(&self) -> &[Node] {
        &self.arena.nodes
    }

    pub(crate) fn name(&self, id: NodeId) -> &str {
        self.arena.name(id.0)
    }

    /// Every owner in this scan. `Node::owner` is 1 + an index into this.
    pub(crate) fn owners(&self) -> &[Owner] {
        &self.arena.owners
    }

    pub(crate) fn times_marked(&self) -> u32 {
        self.times_marked
    }

    pub(crate) fn verdict(&self, id: u32) -> Verdict {
        RuleId::from_u8(self.arena.rules[id as usize]).verdict()
    }

    pub(crate) fn reclaimable(&self, id: NodeId) -> u64 {
        match self.arena.nodes[id.0 as usize].dir {
            NONE if self.verdict(id.0) == Verdict::Safe => self.arena.frees(id.0),
            NONE => 0,
            dir => self.arena.dirs[dir as usize].reclaimable,
        }
    }

    /// Files inside a folder at any depth; 1 for a file or link.
    pub(crate) fn item_count(&self, id: NodeId) -> u64 {
        match self.arena.nodes[id.0 as usize].dir {
            NONE => 1,
            dir => self.arena.dirs[dir as usize].item_count,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{Tree, dir, file, find, link};
    use crate::zone::Zone;
    use std::ffi::OsString;

    fn zone(path: &str, category: Option<Category>, owner: Option<(&str, OwnerKind)>, child_owner: bool) -> Zone {
        let owner = owner.map(|(name, kind)| Owner { name: name.into(), kind, confirmed: true });
        Zone { path: path.into(), category, owner, child_owner, tool_homes: false, rule: crate::rules::RuleId::Default }
    }

    fn info(index: &Index, path: &str) -> NodeInfo {
        index.info(find(index, path)).unwrap()
    }

    fn owner_name(index: &Index, path: &str) -> Option<String> {
        info(index, path).owner.map(|o| o.name)
    }

    #[test]
    fn children_sum_to_parent_and_categories_sum_to_total() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("media", 1), file("a.zip", 2, 10)]);
        t.list(r"C:\media", vec![file("x.mp4", 3, 100), file("y.png", 4, 30), dir("deep", 5)]);
        t.list(r"C:\media\deep", vec![file("z.mp3", 6, 7)]);
        let i = t.finish(&[]);
        let totals = i.totals();
        assert_eq!(totals.disk_bytes, 147);
        assert_eq!(totals.category_bytes.iter().sum::<u64>(), 147);
        assert_eq!(i.info(i.root()).unwrap().disk_size, 147);
        assert_eq!((totals.files, totals.dirs), (4, 2));
        let media = info(&i, r"C:\media");
        assert_eq!((media.disk_size, media.item_count), (137, 3));
        let children: u64 = i.children(i.root()).iter().map(|c| i.info(*c).unwrap().disk_size).sum();
        assert_eq!(children, 147);
        assert_eq!(totals.top_level, vec![("media".to_string(), 137), ("a.zip".to_string(), 10)]);
        assert_eq!(i.category_bytes(find(&i, r"C:\media"))[Category::Videos.index()], 100);
        assert_eq!(totals.category_bytes[Category::Archives.index()], 10);
        assert_eq!(i.files().count(), 4);
    }

    #[test]
    fn hard_links_counted_once_and_attributed_to_store() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("p", 1), dir("s", 2)]);
        t.list(r"C:\p", vec![dir("node_modules", 3)]);
        t.list(r"C:\p\node_modules", vec![file("f", 7, 100)]);
        t.list(r"C:\s", vec![dir("store", 4)]);
        t.list(r"C:\s\store", vec![file("f", 7, 100)]);
        assert_eq!(t.builder.totals().disk_bytes, 100, "running totals count a file once");
        let i = t.finish(&[r"C:\s\store"]);
        let (in_store, in_project) = (info(&i, r"C:\s\store\f"), info(&i, r"C:\p\node_modules\f"));
        assert_eq!((in_store.disk_size, in_project.disk_size), (100, 0));
        assert!(in_store.shared && in_project.shared);
        assert_eq!(i.totals().disk_bytes, 100);
        assert_eq!((info(&i, r"C:\p").disk_size, info(&i, r"C:\s").disk_size), (0, 100));
        assert_eq!(i.totals().files, 2);
    }

    #[test]
    fn without_a_store_first_path_wins() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("b", 1), dir("a", 2)]);
        t.list(r"C:\b", vec![file("x", 7, 100)]);
        t.list(r"C:\a", vec![file("x", 7, 100)]);
        let i = t.finish(&[]);
        assert_eq!((info(&i, r"C:\a\x").disk_size, info(&i, r"C:\b\x").disk_size), (100, 0));
        assert!(info(&i, r"C:\a\x").shared && info(&i, r"C:\b\x").shared);
        assert_eq!(i.totals().disk_bytes, 100);
    }

    #[test]
    fn shared_bytes_use_the_largest_reported_size() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![file("a", 7, 0), file("b", 7, 100), file("solo", 8, 5)]);
        let i = t.finish(&[]);
        assert_eq!((info(&i, r"C:\a").disk_size, info(&i, r"C:\b").disk_size), (100, 0));
        assert!(!info(&i, r"C:\solo").shared);
        assert_eq!(i.totals().disk_bytes, 105);
    }

    fn app_data_zones() -> Vec<Zone> {
        vec![
            zone(r"C:\L", Some(Category::Apps), None, true),
            zone(r"C:\L\pnpm", Some(Category::Development), Some(("pnpm", OwnerKind::Program)), false),
        ]
    }

    #[test]
    fn zone_is_inherited_and_deepest_wins() {
        let mut t = Tree::new(r"C:\", app_data_zones());
        t.list(r"C:\", vec![dir("L", 1)]);
        t.list(r"C:\L", vec![dir("pnpm", 2), dir("Foo", 3), file("loose.mp4", 4, 1)]);
        t.list(r"C:\L\pnpm", vec![dir("store", 5)]);
        t.list(r"C:\L\pnpm\store", vec![file("x.mp4", 6, 50)]);
        t.list(r"C:\L\Foo", vec![file("x.mp4", 7, 20), dir("sub", 8)]);
        t.list(r"C:\L\Foo\sub", vec![file("y.png", 9, 5)]);
        let i = t.finish(&[]);
        let in_store = info(&i, r"C:\L\pnpm\store\x.mp4");
        assert_eq!(in_store.category, Category::Development);
        assert_eq!(in_store.owner, Some(Owner { name: "pnpm".into(), kind: OwnerKind::Program, confirmed: true }));
        let in_foo = info(&i, r"C:\L\Foo\x.mp4");
        assert_eq!(in_foo.category, Category::Apps);
        assert_eq!(in_foo.owner, Some(Owner { name: "Foo".into(), kind: OwnerKind::Program, confirmed: false }));
        assert_eq!(info(&i, r"C:\L\Foo\sub\y.png").category, Category::Apps);
        assert_eq!(owner_name(&i, r"C:\L\Foo\sub\y.png").as_deref(), Some("Foo"));
        assert_eq!(owner_name(&i, r"C:\L\Foo").as_deref(), Some("Foo"));
        assert_eq!(info(&i, r"C:\L\loose.mp4").category, Category::Apps);
        assert_eq!(owner_name(&i, r"C:\L\loose.mp4"), None);
    }

    #[test]
    fn project_root_is_found_and_not_inside_node_modules() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("code", 1)]);
        t.list(r"C:\code", vec![dir("app", 2), file("loose.rs", 3, 1)]);
        t.list(r"C:\code\app", vec![file("package.json", 4, 1), dir("src", 5), dir("node_modules", 6)]);
        t.list(r"C:\code\app\src", vec![file("a.rs", 7, 10)]);
        t.list(r"C:\code\app\node_modules", vec![dir("left-pad", 8)]);
        t.list(r"C:\code\app\node_modules\left-pad", vec![file("package.json", 9, 1), file("index.js", 10, 3)]);
        let i = t.finish(&[]);
        let a = info(&i, r"C:\code\app\src\a.rs");
        assert_eq!(a.category, Category::Development);
        assert_eq!(a.owner, Some(Owner { name: "app".into(), kind: OwnerKind::Project, confirmed: true }));
        assert_eq!(owner_name(&i, r"C:\code\app\node_modules\left-pad\index.js").as_deref(), Some("app"));
        assert_eq!(owner_name(&i, r"C:\code\app").as_deref(), Some("app"));
        assert_eq!(info(&i, r"C:\code\app").category, Category::Development);
        assert_eq!(owner_name(&i, r"C:\code\loose.rs"), None);
        assert_eq!(info(&i, r"C:\code\loose.rs").category, Category::Other);
    }

    #[test]
    fn build_output_with_its_own_package_json_stays_with_the_project() {
        // Next.js writes a package.json into `.next`, and a whole copy of the app into `.next\standalone`.
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("code", 1)]);
        t.list(r"C:\code", vec![dir("shop", 2)]);
        t.list(r"C:\code\shop", vec![file("package.json", 3, 1), dir(".next", 4)]);
        t.list(r"C:\code\shop\.next", vec![file("package.json", 5, 1), dir("standalone", 6)]);
        t.list(r"C:\code\shop\.next\standalone", vec![file("package.json", 7, 1), file("server.js", 8, 9)]);
        let i = t.finish(&[]);
        for path in [r"C:\code\shop\.next\package.json", r"C:\code\shop\.next\standalone\server.js"] {
            assert_eq!(info(&i, path).owner.map(|o| o.name), Some("shop".to_string()), "{path}");
        }
    }

    #[test]
    fn a_package_inside_a_repository_belongs_to_that_repository() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("mono", 1)]);
        t.list(r"C:\mono", vec![dir(".git", 9), file("package.json", 2, 1), dir("packages", 3), dir("src-tauri", 7)]);
        t.list(r"C:\mono\packages", vec![dir("web", 4)]);
        t.list(r"C:\mono\packages\web", vec![file("package.json", 5, 1), file("index.ts", 6, 4)]);
        t.list(r"C:\mono\src-tauri", vec![file("Cargo.toml", 8, 1)]);
        let i = t.finish(&[]);
        // "web" and "src-tauri" are parts of mono, not projects a person would name
        assert_eq!(owner_name(&i, r"C:\mono\packages\web\index.ts").as_deref(), Some("mono"));
        assert_eq!(owner_name(&i, r"C:\mono\src-tauri\Cargo.toml").as_deref(), Some("mono"));
        assert_eq!(owner_name(&i, r"C:\mono\package.json").as_deref(), Some("mono"));
    }

    #[test]
    fn a_repository_inside_a_project_is_its_own_project() {
        // A stray package.json in a folder of projects must not swallow the repositories in it.
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("work", 1)]);
        t.list(r"C:\work", vec![file("package.json", 2, 1), dir("shop", 3)]);
        t.list(r"C:\work\shop", vec![dir(".git", 4), file("readme.md", 5, 1), dir("api", 6)]);
        t.list(r"C:\work\shop\api", vec![file("Cargo.toml", 7, 1)]);
        let i = t.finish(&[]);
        assert_eq!(owner_name(&i, r"C:\work\package.json").as_deref(), Some("work"));
        assert_eq!(owner_name(&i, r"C:\work\shop\readme.md").as_deref(), Some("shop"));
        assert_eq!(owner_name(&i, r"C:\work\shop\api\Cargo.toml").as_deref(), Some("shop"));
    }

    #[test]
    fn outside_a_repository_the_nearest_project_file_wins() {
        // A package.json left in a folder of projects by accident must not swallow them.
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("work", 1)]);
        t.list(r"C:\work", vec![file("package.json", 2, 1), dir("shop", 3), dir("notes", 6)]);
        t.list(r"C:\work\shop", vec![file("pyproject.toml", 4, 1), file("main.py", 5, 1)]);
        t.list(r"C:\work\notes", vec![file("todo.txt", 7, 1)]);
        let i = t.finish(&[]);
        assert_eq!(owner_name(&i, r"C:\work\shop\main.py").as_deref(), Some("shop"));
        assert_eq!(owner_name(&i, r"C:\work\notes\todo.txt").as_deref(), Some("work"));
    }

    #[test]
    fn projects_with_the_same_folder_name_are_told_apart() {
        let mut t = Tree::new(r"C:\", vec![zone(r"C:\Program Files", Some(Category::Apps), None, true)]);
        t.list(r"C:\", vec![dir("a", 1), dir("b", 2), dir("Program Files", 7), dir("solo", 9), dir("only", 12)]);
        t.list(r"C:\a", vec![dir("api", 3)]);
        t.list(r"C:\b", vec![dir("api", 4)]);
        t.list(r"C:\a\api", vec![file("package.json", 5, 1)]);
        t.list(r"C:\b\api", vec![file("package.json", 6, 1)]);
        // a program with the name of a project
        t.list(r"C:\Program Files", vec![dir("solo", 8)]);
        t.list(r"C:\Program Files\solo", vec![file("x.exe", 10, 1)]);
        t.list(r"C:\solo", vec![file("go.mod", 11, 1)]);
        t.list(r"C:\only", vec![file("go.mod", 13, 1)]);
        let i = t.finish(&[]);
        assert_eq!(owner_name(&i, r"C:\a\api\package.json").as_deref(), Some("api (a)"));
        assert_eq!(owner_name(&i, r"C:\b\api\package.json").as_deref(), Some("api (b)"));
        assert_eq!(owner_name(&i, r"C:\solo\go.mod").as_deref(), Some(r"solo (C:\)"));
        assert_eq!(owner_name(&i, r"C:\Program Files\solo\x.exe").as_deref(), Some("solo"));
        assert_eq!(owner_name(&i, r"C:\only\go.mod").as_deref(), Some("only"), "a name used once stays as it is");
    }

    #[test]
    fn a_tool_folder_in_the_profile_is_not_a_project() {
        // .bun, .cache, .vscode: tools keep whole packages there, project files included.
        let mut profile = zone(r"C:\Users\b", None, None, false);
        profile.tool_homes = true;
        let mut t = Tree::new(r"C:\", vec![profile]);
        t.list(r"C:\", vec![dir("Users", 1)]);
        t.list(r"C:\Users", vec![dir("b", 2)]);
        t.list(r"C:\Users\b", vec![dir(".bun", 3), dir("code", 6)]);
        t.list(r"C:\Users\b\.bun", vec![dir("pkg", 4)]);
        t.list(r"C:\Users\b\.bun\pkg", vec![dir(".git", 8), file("package.json", 5, 1)]);
        t.list(r"C:\Users\b\code", vec![file("package.json", 7, 1)]);
        let i = t.finish(&[]);
        assert_eq!(
            info(&i, r"C:\Users\b\.bun\pkg\package.json").owner,
            Some(Owner { name: ".bun".into(), kind: OwnerKind::Program, confirmed: false })
        );
        assert_eq!(owner_name(&i, r"C:\Users\b\code\package.json").as_deref(), Some("code"));
    }

    #[test]
    fn files_windows_keeps_at_the_drive_root_belong_to_windows() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![file("pagefile.sys", 1, 100), file("notes.txt", 2, 1)]);
        let i = t.finish(&[]);
        assert_eq!(
            info(&i, r"C:\pagefile.sys").owner,
            Some(Owner { name: "Windows".into(), kind: OwnerKind::Windows, confirmed: true })
        );
        assert_eq!(owner_name(&i, r"C:\notes.txt"), None);
    }

    #[test]
    fn a_folder_was_last_opened_when_the_newest_file_inside_was() {
        // Listing a folder makes Windows stamp it as opened now, so its own date says nothing.
        let opened = |entry: RawEntry, ms: i64| RawEntry { accessed_ms: ms, ..entry };
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![opened(dir("docs", 1), 9_000_000)]);
        t.list(
            r"C:\docs",
            vec![opened(file("a.txt", 2, 1), 1_000_000), opened(dir("old", 3), 9_000_000), opened(dir("empty", 5), 9_000_000)],
        );
        t.list(r"C:\docs\old", vec![opened(file("b.txt", 4, 1), 2_000_000)]);
        t.list(r"C:\docs\empty", vec![]);
        let i = t.finish(&[]);
        assert_eq!(info(&i, r"C:\docs").accessed_ms, 2_000_000);
        assert_eq!(info(&i, r"C:\docs\old").accessed_ms, 2_000_000);
        assert_eq!(info(&i, r"C:\docs\empty").accessed_ms, 0);
        assert_eq!(info(&i, r"C:\docs\a.txt").accessed_ms, 1_000_000);
    }

    #[test]
    fn a_folder_that_refused_access_says_so() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("locked", 1), dir("open", 2)]);
        let locked = t.dir_id(r"C:\locked");
        t.builder.mark_unreadable(locked);
        t.list(r"C:\open", vec![]);
        let i = t.finish(&[]);
        assert!(info(&i, r"C:\locked").unreadable);
        assert!(!info(&i, r"C:\open").unreadable);
    }

    #[test]
    fn a_folder_scanned_alone_keeps_the_project_it_is_in() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("app", 1)]);
        t.list(r"C:\app", vec![dir(".git", 2), dir("src", 3)]);
        t.list(r"C:\app\src", vec![file("main.rs", 4, 5)]);
        let whole = t.finish(&[]);
        let above = whole.inherited(find(&whole, r"C:\app\src")).unwrap();
        assert!(whole.inherited(find(&whole, r"C:\app\src\main.rs")).is_none(), "only a folder can be scanned");

        // The marker (.git) is above the folder, where a scan of the folder alone cannot see it.
        let mut alone = IndexBuilder::inheriting(r"C:\app\src".into(), Classifier::new(vec![]), above);
        let root = alone.root();
        let walk = alone.add_listing(root, vec![file("main.rs", 4, 5), dir("tool", 6)]);
        alone.add_listing(walk[0].0, vec![file("Cargo.toml", 7, 1)]);
        let i = alone.finish(&[], 0);
        let main = info(&i, r"C:\app\src\main.rs");
        assert_eq!(main.owner.map(|o| (o.name, o.kind)), Some(("app".to_string(), OwnerKind::Project)));
        assert_eq!(main.category, Category::Development);
        assert_eq!(owner_name(&i, r"C:\app\src").as_deref(), Some("app"));
        assert_eq!(owner_name(&i, r"C:\app\src\tool\Cargo.toml").as_deref(), Some("app"), "still inside the repository");
    }

    #[test]
    fn no_projects_inside_a_program_location() {
        let mut t = Tree::new(r"C:\", vec![zone(r"C:\Program Files", Some(Category::Apps), None, true)]);
        t.list(r"C:\", vec![dir("Program Files", 1)]);
        t.list(r"C:\Program Files", vec![dir("Foo", 2)]);
        t.list(r"C:\Program Files\Foo", vec![file("package.json", 3, 1)]);
        let i = t.finish(&[]);
        let f = info(&i, r"C:\Program Files\Foo\package.json");
        assert_eq!(f.category, Category::Apps);
        assert_eq!(f.owner, Some(Owner { name: "Foo".into(), kind: OwnerKind::Program, confirmed: false }));
    }

    #[test]
    fn drive_root_and_known_folders_are_never_project_roots() {
        let mut t = Tree::new(r"C:\", vec![zone(r"C:\Users\b", None, None, false)]);
        t.list(r"C:\", vec![file("package.json", 1, 1), dir("stuff", 2), dir("Users", 3)]);
        t.list(r"C:\stuff", vec![file("a.txt", 4, 2)]);
        t.list(r"C:\Users", vec![dir("b", 5)]);
        t.list(r"C:\Users\b", vec![dir(".git", 6), file("notes.txt", 7, 3), dir("code", 8)]);
        t.list(r"C:\Users\b\code", vec![dir("app", 9)]);
        t.list(r"C:\Users\b\code\app", vec![file("Cargo.toml", 10, 1), file("main.rs", 11, 2)]);
        let i = t.finish(&[]);
        assert_eq!(owner_name(&i, r"C:\stuff\a.txt"), None);
        assert_eq!(info(&i, r"C:\stuff\a.txt").category, Category::Documents);
        assert_eq!(owner_name(&i, r"C:\Users\b\notes.txt"), None);
        assert_eq!(owner_name(&i, r"C:\Users\b\code\app\main.rs").as_deref(), Some("app"));
        assert_eq!(info(&i, r"C:\Users\b\code\app\main.rs").category, Category::Development);
    }

    #[test]
    fn links_are_recorded_not_walked() {
        let mut t = Tree::new(r"C:\", vec![]);
        let root = t.builder.root();
        let walk = t.builder.add_listing(root, vec![link("j", r"D:\elsewhere"), dir("real", 1)]);
        assert_eq!(walk.len(), 1);
        assert!(walk[0].1.ends_with("real"));
        let i = t.finish(&[]);
        let j = info(&i, r"C:\j");
        assert_eq!(j.kind, NodeKind::Link);
        assert_eq!((j.disk_size, j.item_count), (0, 1));
        assert_eq!(j.link_target.as_deref(), Some(r"D:\elsewhere"));
        assert_eq!(info(&i, r"C:\real").kind, NodeKind::Dir);
    }

    #[test]
    fn system_root_files_are_system() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![file("pagefile.sys", 1, 100), dir("code", 2)]);
        t.list(r"C:\code", vec![file("pagefile.sys", 3, 5)]);
        let i = t.finish(&[]);
        assert_eq!(info(&i, r"C:\pagefile.sys").category, Category::System);
        assert_eq!(info(&i, r"C:\code\pagefile.sys").category, Category::Other);
    }

    #[test]
    fn dir_category_is_the_largest_share() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("m", 1), dir("empty", 2)]);
        t.list(r"C:\m", vec![file("a.mp4", 3, 10), file("b.png", 4, 90)]);
        let i = t.finish(&[]);
        assert_eq!(info(&i, r"C:\m").category, Category::Images);
        assert_eq!(info(&i, r"C:\empty").category, Category::Other);
    }

    #[test]
    fn unreadable_directories_are_listed() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("d", 1)]);
        let d = t.dir_id(r"C:\d");
        t.builder.mark_unreadable(d);
        let i = t.finish(&[]);
        assert_eq!(i.unreadable(), vec![std::path::PathBuf::from(r"C:\d")]);
    }

    #[test]
    fn non_unicode_name_round_trips_in_path() {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        let mut bad = file("placeholder", 9, 5);
        bad.name = OsString::from_wide(&[0xD800, 0x61]); // unpaired surrogate, then 'a'
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("x", 1)]);
        t.list(r"C:\x", vec![bad]);
        let i = t.finish(&[]);
        let id = i.children(find(&i, r"C:\x"))[0];
        let info = i.info(id).unwrap();
        assert!(!info.name.is_empty()); // lossy, for display
        assert_eq!(info.disk_size, 5);
        let path = i.path(id).unwrap();
        assert_eq!(path.file_name().unwrap().encode_wide().collect::<Vec<_>>(), vec![0xD800, 0x61]);
        assert_eq!(path.parent().unwrap(), std::path::Path::new(r"C:\x"));
    }

    #[test]
    fn a_folder_scan_inherits_what_is_known_above_it() {
        let mut t = Tree::new(r"C:\L\Foo\sub", app_data_zones());
        t.list(r"C:\L\Foo\sub", vec![file("y.png", 1, 5)]);
        let i = t.finish(&[]);
        let y = info(&i, r"C:\L\Foo\sub\y.png");
        assert_eq!(y.category, Category::Apps);
        assert_eq!(y.owner.unwrap().name, "Foo");

        // Below node_modules nothing is a project, even when the scan starts there.
        let mut t = Tree::new(r"C:\code\app\node_modules\x", vec![]);
        t.list(r"C:\code\app\node_modules\x", vec![file("package.json", 1, 1)]);
        let i = t.finish(&[]);
        assert_eq!(owner_name(&i, r"C:\code\app\node_modules\x\package.json"), None);
    }

    #[test]
    fn running_totals_show_top_level_sizes() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("media", 1), file("a.zip", 2, 10)]);
        t.list(r"C:\media", vec![file("x.mp4", 3, 100)]);
        let totals = t.builder.totals();
        assert_eq!((totals.files, totals.dirs, totals.disk_bytes), (2, 1, 110));
        assert_eq!(totals.top_level, vec![("media".to_string(), 100), ("a.zip".to_string(), 10)]);
        assert_eq!(totals.category_bytes[Category::Videos.index()], 100);
    }

    #[test]
    fn unknown_ids_give_nothing() {
        let i = Tree::new(r"C:\", vec![]).finish(&[]);
        assert!(i.info(NodeId(99)).is_none() && i.path(NodeId(99)).is_none());
        assert!(i.children(NodeId(99)).is_empty());
        assert_eq!(i.len(), 1);
    }

    #[test]
    fn a_node_stays_small() {
        // Millions of these are held in memory at once.
        assert!(std::mem::size_of::<Node>() <= 48);
    }


    #[test]
    fn folders_in_a_games_library_are_games_by_name() {
        let mut t = Tree::new(r"C:\", vec![zone(r"C:\Games", Some(Category::Games), None, true)]);
        t.list(r"C:\", vec![dir("Games", 1)]);
        t.list(r"C:\Games", vec![dir("Portal", 2)]);
        t.list(r"C:\Games\Portal", vec![file("data.pak", 3, 9)]);
        let i = t.finish(&[]);
        let pak = info(&i, r"C:\Games\Portal\data.pak");
        assert_eq!(pak.category, Category::Games);
        assert_eq!(pak.owner, Some(Owner { name: "Portal".into(), kind: OwnerKind::Game, confirmed: false }));
    }
}
