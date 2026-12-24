//! Builders for tests: directory entries and whole indexes, without touching a disk.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::index::{Index, IndexBuilder, Inherited, NodeId};
use crate::rules::RuleId;
use crate::winfs::RawEntry;
use crate::zone::{Classifier, Zone};

const DIRECTORY: u32 = 0x10;
const NORMAL: u32 = 0x80;
const REPARSE_POINT: u32 = 0x400;
const JUNCTION_TAG: u32 = 0xA000_0003;

fn entry(name: &str, id: u64, attributes: u32) -> RawEntry {
    RawEntry {
        name: name.into(),
        attributes,
        reparse_tag: 0,
        logical_size: 0,
        disk_size: 0,
        created_ms: 0,
        modified_ms: 0,
        accessed_ms: 0,
        file_id: id,
        link_target: None,
    }
}

/// A file taking `bytes` on disk. Entries with the same `id` are hard links to one file.
pub fn file(name: &str, id: u64, bytes: u64) -> RawEntry {
    RawEntry { logical_size: bytes, disk_size: bytes, ..entry(name, id, NORMAL) }
}

pub fn dir(name: &str, id: u64) -> RawEntry {
    entry(name, id, DIRECTORY)
}

/// A junction pointing at `target`.
pub fn link(name: &str, target: &str) -> RawEntry {
    RawEntry { reparse_tag: JUNCTION_TAG, link_target: Some(target.into()), ..entry(name, 0, DIRECTORY | REPARSE_POINT) }
}

/// Feeds listings to an `IndexBuilder` by path instead of by id.
pub struct Tree {
    pub builder: IndexBuilder,
    dirs: HashMap<PathBuf, NodeId>,
}

impl Tree {
    pub fn new(root: &str, zones: Vec<Zone>) -> Tree {
        Tree::with_classifier(root, Classifier::new(zones))
    }

    pub fn with_classifier(root: &str, classifier: Classifier) -> Tree {
        Tree::around(root, IndexBuilder::new(root.into(), classifier))
    }

    /// A scan of one folder of an earlier scan, with what that scan knew about it.
    pub fn inheriting(root: &str, classifier: Classifier, above: Inherited) -> Tree {
        Tree::around(root, IndexBuilder::inheriting(root.into(), classifier, above))
    }

    fn around(root: &str, builder: IndexBuilder) -> Tree {
        let dirs = HashMap::from([(PathBuf::from(root), builder.root())]);
        Tree { builder, dirs }
    }

    /// Adds the listing of `dir`, which must be the root or a folder an earlier listing held.
    pub fn list(&mut self, dir: &str, entries: Vec<RawEntry>) -> &mut Tree {
        let id = self.dir_id(dir);
        for (child, path) in self.builder.add_listing(id, entries) {
            self.dirs.insert(path, child);
        }
        self
    }

    pub fn dir_id(&self, dir: &str) -> NodeId {
        *self.dirs.get(Path::new(dir)).unwrap_or_else(|| panic!("{dir} was not in any listing"))
    }

    /// Says the folder holds a valid CACHEDIR.TAG file, as the scanner does after reading it.
    pub fn tag(&mut self, dir: &str) -> &mut Tree {
        let id = self.dir_id(dir);
        self.builder.mark_cache_tagged(id);
        self
    }

    /// Finished at time zero: every date counts as recent, so nothing is old.
    pub fn finish(self, shared_stores: &[&str]) -> Index {
        self.finish_at(shared_stores, 0)
    }

    pub fn finish_at(self, shared_stores: &[&str], now_ms: i64) -> Index {
        self.builder.finish(&shared_stores.iter().map(PathBuf::from).collect::<Vec<_>>(), now_ms)
    }
}

/// A known location with that rule: no category, no owner.
pub fn ruled(path: &str, rule: RuleId) -> Zone {
    Zone { path: path.into(), category: None, owner: None, child_owner: false, tool_homes: false, rule }
}

/// Lists `root`, a folder an earlier listing held, as a project with full proof for its
/// `node_modules`: `package.json`, `pnpm-lock.yaml` and `node_modules\x\index.js` (100 bytes).
pub fn project(t: &mut Tree, root: &str) {
    t.list(root, vec![file("package.json", 0, 1), file("pnpm-lock.yaml", 0, 1), dir("node_modules", 0)]);
    t.list(&format!(r"{root}\node_modules"), vec![dir("x", 0)]);
    t.list(&format!(r"{root}\node_modules\x"), vec![file("index.js", 0, 100)]);
}

/// The node at `path`, found by walking names down from the root.
pub fn find(index: &Index, path: &str) -> NodeId {
    let root = index.path(index.root()).unwrap();
    let mut id = index.root();
    for part in Path::new(path).strip_prefix(&root).unwrap().components() {
        let name = part.as_os_str().to_string_lossy();
        id = *index
            .children(id)
            .iter()
            .find(|c| index.info(**c).unwrap().name == name)
            .unwrap_or_else(|| panic!("{path}: nothing called {name}"));
    }
    id
}

const DAY_MS: i64 = 86_400_000;

pub fn aged(mut entry: RawEntry, now_ms: i64, modified_days_ago: i64, created_days_ago: i64) -> RawEntry {
    entry.modified_ms = now_ms - modified_days_ago * DAY_MS;
    entry.accessed_ms = entry.modified_ms;
    entry.created_ms = now_ms - created_days_ago * DAY_MS;
    entry
}

/// A small drive with two videos, a picture and one project:
///
/// | Path                                  | Bytes | Category    | Modified     | Created      |
/// |---------------------------------------|-------|-------------|--------------|--------------|
/// | `C:\media\holiday.mp4`                | 500   | Videos      | 10 days ago  | 20 days ago  |
/// | `C:\media\old.mp4`                    | 300   | Videos      | 4 years ago  | 5 years ago  |
/// | `C:\media\pic.png`                    | 50    | Images      | 200 days ago | 300 days ago |
/// | `C:\code\app\package.json`            | 1     | Development | 10 days ago  | 400 days ago |
/// | `C:\code\app\node_modules\x\index.js` | 100   | Development | 2 years ago  | 3 years ago  |
pub fn sample_index(now_ms: i64) -> Index {
    let mut t = Tree::new(r"C:\", vec![]);
    t.list(r"C:\", vec![dir("media", 1), dir("code", 2)]);
    t.list(
        r"C:\media",
        vec![
            aged(file("holiday.mp4", 3, 500), now_ms, 10, 20),
            aged(file("old.mp4", 4, 300), now_ms, 4 * 365, 5 * 365),
            aged(file("pic.png", 5, 50), now_ms, 200, 300),
        ],
    );
    t.list(r"C:\code", vec![dir("app", 6)]);
    t.list(r"C:\code\app", vec![aged(file("package.json", 7, 1), now_ms, 10, 400), dir("node_modules", 8)]);
    t.list(r"C:\code\app\node_modules", vec![dir("x", 9)]);
    t.list(r"C:\code\app\node_modules\x", vec![aged(file("index.js", 10, 100), now_ms, 2 * 365, 3 * 365)]);
    t.finish(&[])
}

/// A small judged drive:
///
/// | Path                                  | Bytes | Verdict                    |
/// |---------------------------------------|-------|----------------------------|
/// | `C:\code\app\package.json`            | 1     | Review                     |
/// | `C:\code\app\pnpm-lock.yaml`          | 1     | Review                     |
/// | `C:\code\app\src\main.ts`            | 10    | Review                     |
/// | `C:\code\app\node_modules\x\index.js` | 100   | Safe (rule `NodeModules`)  |
/// | `C:\Windows\notepad.exe`              | 50    | Keep (rule `System`)       |
/// | `C:\media\clip.mp4`                   | 500   | Review                     |
/// | `C:\j` -> `D:\elsewhere`              | 0     | Review (a link)            |
///
/// Every file was changed 30 days before `now_ms` and created 60 days before it.
pub fn judged_index(now_ms: i64) -> Index {
    let old = |name: &str, bytes: u64| aged(file(name, 0, bytes), now_ms, 30, 60);
    let mut t = Tree::new(r"C:\", vec![ruled(r"C:\Windows", RuleId::System)]);
    t.list(r"C:\", vec![dir("code", 0), dir("Windows", 0), dir("media", 0), link("j", r"D:\elsewhere")]);
    t.list(r"C:\code", vec![dir("app", 0)]);
    t.list(
        r"C:\code\app",
        vec![old("package.json", 1), old("pnpm-lock.yaml", 1), dir("src", 0), dir("node_modules", 0)],
    );
    t.list(r"C:\code\app\src", vec![old("main.ts", 10)]);
    t.list(r"C:\code\app\node_modules", vec![dir("x", 0)]);
    t.list(r"C:\code\app\node_modules\x", vec![old("index.js", 100)]);
    t.list(r"C:\Windows", vec![old("notepad.exe", 50)]);
    t.list(r"C:\media", vec![old("clip.mp4", 500)]);
    t.finish_at(&[], now_ms)
}
