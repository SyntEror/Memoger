//! Answers one page of rows at a time: a folder's children, every file, or files in groups,
//! with sorting and filtering. The interface never holds the whole tree.

use std::cmp::Ordering;
use std::collections::HashMap;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::category::Category;
use crate::duplicates::Duplicates;
use crate::index::{Index, Node, NodeId, NodeInfo, NodeKind};
use crate::frees::link_counts;
use crate::leftovers::{Project, projects};
use crate::rules::Verdict;
use crate::snapshot::{Grown, Snapshot, grew};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Scope {
    /// The direct children of one folder. Only the category and text filters apply.
    Children { parent: NodeId },
    /// Every file in the scan.
    Files,
    /// One row per group of the files that pass the filter.
    Groups { by: GroupBy },
    /// The topmost items with this verdict: those whose parent has another verdict, or is the
    /// scan root, which is never listed itself. The category, owner and text filters apply, to
    /// the row itself.
    Roots { verdict: Verdict },
    /// The topmost files and folders of at least `min_size` bytes where nothing, at any depth,
    /// was created or changed in the last `days` days. What must be kept, a folder that holds
    /// such a thing, and one that holds a folder Windows refused are never listed. The category,
    /// owner and text filters apply, to the row itself.
    #[serde(rename_all = "camelCase")]
    Untouched { min_size: u64, days: u32 },
    /// The projects with Safe build output, what frees the most first, whatever sort is asked
    /// for. With `idle_days`, only those not worked on for that long. Only the text filter
    /// applies, to the project's name.
    #[serde(rename_all = "camelCase")]
    Projects { idle_days: Option<u32> },
    /// The Safe build output of the project whose folder this is.
    ProjectFolders { project: NodeId },
    /// The sets of files with the same contents that the last search found, what keeping one copy
    /// frees the most first, whatever sort is asked for. A set with fewer than two copies in
    /// place is left out. Only the text filter applies, to the copies' names.
    Duplicates,
    /// The folders that gained the most since the earlier scan taken at that time, which
    /// `QueryEngine::compare_with` was given. Largest gain first, whatever sort is asked for.
    /// Only the category and text filters apply.
    #[serde(rename_all = "camelCase")]
    Grew { since: i64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GroupBy {
    Category,
    Owner,
    FileType,
    AgeBand,
    Verdict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sort {
    Size,
    Created,
    Modified,
    Accessed,
    Name,
    ItemCount,
    /// What removing the Safe items in the row would give back.
    Reclaimable,
}

/// How long ago a file was last modified.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgeBand {
    /// Under 30 days.
    ThisMonth,
    /// Under 365 days.
    ThisYear,
    /// Under 1,095 days.
    OneToThreeYears,
    Older,
}

impl AgeBand {
    const ALL: [AgeBand; 4] = [AgeBand::ThisMonth, AgeBand::ThisYear, AgeBand::OneToThreeYears, AgeBand::Older];

    fn of(modified_s: u32, now_s: i64) -> AgeBand {
        match (now_s - modified_s as i64) / 86_400 {
            ..30 => AgeBand::ThisMonth,
            30..365 => AgeBand::ThisYear,
            365..1_095 => AgeBand::OneToThreeYears,
            _ => AgeBand::Older,
        }
    }
}

/// Every field is optional. A group row's `key` goes into the matching field to open the group.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Filter {
    pub category: Option<Category>,
    /// An owner's name. The empty string selects files with no known owner.
    pub owner: Option<String>,
    /// A lowercase extension without the dot. The empty string selects files with none.
    pub file_type: Option<String>,
    pub age_band: Option<AgeBand>,
    pub min_size: Option<u64>,
    /// Inclusive range, Unix milliseconds.
    pub created: Option<(i64, i64)>,
    pub modified: Option<(i64, i64)>,
    /// Matches a file's name or the name of any folder above it, ignoring case.
    pub text: Option<String>,
    pub verdict: Option<Verdict>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Query {
    pub scope: Scope,
    #[serde(default)]
    pub filter: Filter,
    pub sort: Sort,
    pub descending: bool,
    pub offset: usize,
    /// At most 500 rows are returned whatever is asked.
    pub limit: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "row", rename_all = "camelCase")]
pub enum Row {
    Item(NodeInfo),
    Grown(GrownRow),
    Project(ProjectRow),
    Copies(CopiesRow),
    /// For category, age-band and verdict groups the label is the key: the interface has the words.
    #[serde(rename_all = "camelCase")]
    Group { key: String, label: String, disk_size: u64, count: u64 },
}

/// A folder that takes more space than it did.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrownRow {
    #[serde(flatten)]
    pub info: NodeInfo,
    pub path: String,
    /// `None` when it was not there, or was under 10 MB.
    pub then: Option<u64>,
    pub gain: u64,
}

/// Files with exactly the same contents.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopiesRow {
    /// The nominal size of each.
    pub size: u64,
    /// What keeping one copy gives back at most.
    pub frees: u64,
    pub copies: Vec<CopyRow>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyRow {
    pub info: NodeInfo,
    pub path: String,
    /// Every name of this one file. It leaves the drive when all of them go.
    pub nodes: Vec<NodeId>,
    /// The folders around the first name, up to the scan's root: with one of them on the
    /// removal list, this copy goes too.
    pub inside: Vec<NodeId>,
    /// Moved to the holding area.
    pub gone: bool,
}

/// A project and what it could rebuild.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRow {
    /// The project's own folder.
    pub id: NodeId,
    pub name: String,
    pub path: String,
    /// Its Safe build-output folders: their size, and what they free together.
    pub folders: Vec<NodeId>,
    pub size: u64,
    pub frees: u64,
    pub last_worked_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    /// Rows the whole query has, of which `rows` is one page.
    pub total: usize,
    pub rows: Vec<Row>,
}

const MAX_LIMIT: usize = 500;

enum Answer {
    Items(Vec<NodeId>),
    Groups(Vec<Row>),
    Grown(Vec<Grown>),
    Projects(Vec<Project>),
    /// Places in `Duplicates::sets`.
    Copies(Vec<usize>),
}

/// Runs queries against one index and remembers the last full answer, so paging through it
/// costs nothing. Make a new engine for each scan.
#[derive(Default)]
pub struct QueryEngine {
    /// The last query, without its offset and limit but with how often the index had been
    /// marked, and its whole answer.
    last: Option<((Scope, Filter, Sort, bool, u32), Answer)>,
    /// The earlier scan the drive is compared with.
    earlier: Option<Snapshot>,
    duplicates: Option<Duplicates>,
}

impl QueryEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// The scan "What grew" looks back at from now on.
    pub fn compare_with(&mut self, earlier: Snapshot) {
        self.earlier = Some(earlier);
    }

    /// Whether the scan taken at that time is the one it looks back at.
    pub fn compares_with(&self, at_ms: i64) -> bool {
        self.earlier.as_ref().is_some_and(|earlier| earlier.of.at_ms == at_ms)
    }

    /// What the last search for duplicates found, or `None` to forget it.
    pub fn set_duplicates(&mut self, duplicates: Option<Duplicates>) {
        self.duplicates = duplicates;
        self.last = None;
    }

    pub fn duplicates(&self) -> Option<&Duplicates> {
        self.duplicates.as_ref()
    }

    /// `now_ms` is today, for the age bands.
    pub fn run(&mut self, index: &Index, q: &Query, now_ms: i64) -> Page {
        let key = (q.scope.clone(), q.filter.clone(), q.sort, q.descending, index.times_marked());
        if self.last.as_ref().map(|(k, _)| k) != Some(&key) {
            let answer = self.answer(index, q, now_ms / 1000);
            self.last = Some((key, answer));
        }
        let limit = q.limit.min(MAX_LIMIT);
        match &self.last.as_ref().expect("just set").1 {
            Answer::Groups(rows) => {
                Page { total: rows.len(), rows: rows.iter().skip(q.offset).take(limit).cloned().collect() }
            }
            Answer::Items(ids) => {
                // In a folder view filtered to one category, a folder shows that category's bytes.
                let shown_category = match q.scope {
                    Scope::Children { .. } => q.filter.category,
                    _ => None,
                };
                let rows = ids
                    .iter()
                    .skip(q.offset)
                    .take(limit)
                    .filter_map(|&id| {
                        let mut info = index.info(id)?;
                        if let (Some(category), NodeKind::Dir) = (shown_category, info.kind) {
                            info.disk_size = index.category_bytes(id)[category.index()];
                        }
                        Some(Row::Item(info))
                    })
                    .collect();
                Page { total: ids.len(), rows }
            }
            Answer::Grown(all) => {
                let row = |grown: &Grown| {
                    let (info, path) = (index.info(grown.id)?, index.path(grown.id)?);
                    let path = path.to_string_lossy().into_owned();
                    Some(Row::Grown(GrownRow { info, path, then: grown.then, gain: grown.gain }))
                };
                Page { total: all.len(), rows: all.iter().skip(q.offset).take(limit).filter_map(row).collect() }
            }
            Answer::Copies(all) => {
                let sets = self.duplicates.as_ref().map(|known| known.sets.as_slice()).unwrap_or_default();
                let copy = |copy: &crate::duplicates::Copy| {
                    let name = copy.names[0];
                    let mut inside = Vec::new();
                    let mut above = index.info(name)?.parent;
                    while let Some(at) = above {
                        inside.push(at);
                        above = index.info(at)?.parent;
                    }
                    let path = index.path(name)?.to_string_lossy().into_owned();
                    Some(CopyRow { info: index.info(name)?, path, nodes: copy.names.clone(), inside, gone: copy.is_gone(index) })
                };
                let row = |&at: &usize| {
                    let set = &sets[at];
                    Row::Copies(CopiesRow { size: set.size, frees: set.frees(index), copies: set.copies.iter().filter_map(copy).collect() })
                };
                Page { total: all.len(), rows: all.iter().skip(q.offset).take(limit).map(row).collect() }
            }
            Answer::Projects(all) => {
                let row = |project: &Project| {
                    let path = index.path(project.root)?.to_string_lossy().into_owned();
                    let Project { root: id, name, folders, size, frees, last_worked_ms } = project.clone();
                    Some(Row::Project(ProjectRow { id, name, path, folders, size, frees, last_worked_ms }))
                };
                Page { total: all.len(), rows: all.iter().skip(q.offset).take(limit).filter_map(row).collect() }
            }
        }
    }

    fn answer(&self, index: &Index, q: &Query, now_s: i64) -> Answer {
        match q.scope {
            Scope::Grew { since } => {
                let earlier = self.earlier.as_ref().filter(|earlier| earlier.of.at_ms == since);
                let mut grown = earlier.map(|earlier| grew(index, earlier)).unwrap_or_default();
                let text = search_text(&q.filter);
                grown.retain(|grown| {
                    let node = &index.nodes()[grown.id.0 as usize];
                    q.filter.category.is_none_or(|c| node.category() == c)
                        && text.as_deref().is_none_or(|t| contains_lower(index.name(grown.id), t))
                });
                Answer::Grown(grown)
            }
            Scope::Duplicates => {
                let sets = self.duplicates.as_ref().map(|known| known.sets.as_slice()).unwrap_or_default();
                let text = search_text(&q.filter);
                let shown = |set: &crate::duplicates::Set| {
                    set.copies.iter().filter(|copy| !copy.is_gone(index)).count() > 1
                        && text.as_deref().is_none_or(|t| set.copies.iter().any(|copy| contains_lower(index.name(copy.names[0]), t)))
                };
                let mut all: Vec<usize> = (0..sets.len()).filter(|&at| shown(&sets[at])).collect();
                all.sort_by_key(|&at| std::cmp::Reverse(sets[at].frees(index)));
                Answer::Copies(all)
            }
            _ => list(index, q, now_s),
        }
    }
}

fn search_text(filter: &Filter) -> Option<String> {
    filter.text.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_lowercase)
}

/// The answers that need nothing but the scan.
fn list(index: &Index, q: &Query, now_s: i64) -> Answer {
    let text = search_text(&q.filter);
    match &q.scope {
        Scope::Children { parent } => {
            let category = q.filter.category;
            let size = |id: NodeId| match category {
                Some(c) => index.category_bytes(id)[c.index()],
                None => index.nodes()[id.0 as usize].disk_size,
            };
            let mut ids: Vec<NodeId> = index
                .children(*parent)
                .iter()
                .copied()
                .filter(|&id| {
                    let node = &index.nodes()[id.0 as usize];
                    let in_category = match category {
                        None => true,
                        Some(c) if node.kind() == NodeKind::Dir => index.category_bytes(id)[c.index()] > 0,
                        Some(c) => node.category() == c,
                    };
                    !node.is_gone() && in_category && text.as_deref().is_none_or(|t| contains_lower(index.name(id), t))
                })
                .collect();
            sort_items(index, &mut ids, q.sort, q.descending, &size);
            Answer::Items(ids)
        }
        Scope::Files => {
            let matcher = Matcher::new(index, &q.filter, text.as_deref(), now_s);
            let nodes = index.nodes();
            let mut ids: Vec<NodeId> = (0..nodes.len() as u32)
                .into_par_iter()
                .filter(|&id| matcher.file(id, &nodes[id as usize]))
                .map(NodeId)
                .collect();
            sort_items(index, &mut ids, q.sort, q.descending, &|id: NodeId| nodes[id.0 as usize].disk_size);
            Answer::Items(ids)
        }
        Scope::Groups { by } => {
            let matcher = Matcher::new(index, &q.filter, text.as_deref(), now_s);
            Answer::Groups(groups(index, *by, &matcher, q.sort, q.descending, now_s))
        }
        Scope::Roots { verdict } => topmost(index, q, text.as_deref(), &|id, node| {
            index.verdict(id) == *verdict && (node.parent == 0 || index.verdict(node.parent) != *verdict)
        }),
        Scope::Untouched { min_size, days } => {
            let untouched = untouched(index, *min_size, *days, now_s);
            topmost(index, q, text.as_deref(), &|id, _| untouched.binary_search(&NodeId(id)).is_ok())
        }
        Scope::Projects { idle_days } => {
            let mut all = projects(index, link_counts(index));
            all.retain(|project| {
                let idle = idle_days.is_none_or(|days| {
                    project.last_worked_ms.is_some_and(|worked| worked / 1000 <= now_s - days as i64 * 86_400)
                });
                idle && text.as_deref().is_none_or(|t| contains_lower(&project.name, t))
            });
            Answer::Projects(all)
        }
        Scope::ProjectFolders { project } => {
            // The folders alone are needed here, not what they free.
            let folders = projects(index, None).into_iter().find(|p| p.root == *project).map(|p| p.folders).unwrap_or_default();
            topmost(index, q, text.as_deref(), &|id, _| folders.binary_search(&NodeId(id)).is_ok())
        }
        // Answered by the engine, which holds what they need.
        Scope::Grew { .. } => Answer::Grown(Vec::new()),
        Scope::Duplicates => Answer::Copies(Vec::new()),
    }
}

/// The items `chosen` picks that pass the filters a row of its own can answer. The root,
/// item 0, is never one of them.
fn topmost(index: &Index, q: &Query, text: Option<&str>, chosen: &(dyn Fn(u32, &Node) -> bool + Sync)) -> Answer {
    let nodes = index.nodes();
    let owners = owner_matches(index, &q.filter);
    let mut ids: Vec<NodeId> = (1..nodes.len() as u32)
        .into_par_iter()
        .filter(|&id| {
            let node = &nodes[id as usize];
            chosen(id, node)
                && !node.is_gone()
                && q.filter.category.is_none_or(|c| node.category() == c)
                && owners.as_ref().is_none_or(|ok| ok[node.owner as usize])
                && text.is_none_or(|t| contains_lower(index.name(NodeId(id)), t))
        })
        .map(NodeId)
        .collect();
    sort_items(index, &mut ids, q.sort, q.descending, &|id: NodeId| nodes[id.0 as usize].disk_size);
    Answer::Items(ids)
}

/// What `Scope::Untouched` lists before any filter, in scan order.
pub(crate) fn untouched(index: &Index, min_size: u64, days: u32, now_s: i64) -> Vec<NodeId> {
    let touched = touched(index, now_s - days as i64 * 86_400);
    let nodes = index.nodes().iter().enumerate().skip(1);
    nodes
        .filter(|(id, node)| {
            !touched[*id]
                && (node.parent == 0 || touched[node.parent as usize])
                && node.kind() != NodeKind::Link
                && node.disk_size >= min_size
        })
        .map(|(id, _)| NodeId(id as u32))
        .collect()
}

/// Per item: it, or anything in it, was created or changed after `cutoff_s`, must be kept, or
/// could not be read. A missing date is never "old".
fn touched(index: &Index, cutoff_s: i64) -> Vec<bool> {
    let nodes = index.nodes();
    let recent = |seconds: u32| seconds == 0 || seconds as i64 > cutoff_s;
    let mut touched = vec![false; nodes.len()];
    // From the end every folder is told by everything in it before it tells the one around it.
    for id in (1..nodes.len()).rev() {
        let node = &nodes[id];
        touched[id] |= recent(node.created)
            || recent(node.modified)
            || node.is_unreadable()
            || index.verdict(id as u32) == Verdict::Keep;
        touched[node.parent as usize] |= touched[id];
    }
    touched
}

/// Per owner slot (0 is "no owner"): does it carry the wanted name? `None` when any will do.
fn owner_matches(index: &Index, filter: &Filter) -> Option<Vec<bool>> {
    let wanted = filter.owner.as_ref()?;
    Some(std::iter::once(wanted.is_empty()).chain(index.owners().iter().map(|o| &o.name == wanted)).collect())
}

/// Decides whether a file passes a filter. Built once per query.
struct Matcher<'a> {
    index: &'a Index,
    filter: &'a Filter,
    now_s: i64,
    /// Lowercase search text.
    text: Option<&'a str>,
    /// Per node: a folder whose name, or the name of a folder above it, matches the text.
    folder_matches: Vec<bool>,
    owner_matches: Option<Vec<bool>>,
}

impl<'a> Matcher<'a> {
    fn new(index: &'a Index, filter: &'a Filter, text: Option<&'a str>, now_s: i64) -> Self {
        let nodes = index.nodes();
        let mut folder_matches = Vec::new();
        if let Some(text) = text {
            // ponytail: text does not match across a path separator; build full paths if that is ever wanted
            // A folder always comes before what is inside it, so one pass in order is enough.
            // The root is skipped: its name is the scanned path itself.
            folder_matches = vec![false; nodes.len()];
            for id in 1..nodes.len() {
                let node = &nodes[id];
                if node.kind() == NodeKind::Dir {
                    folder_matches[id] =
                        folder_matches[node.parent as usize] || contains_lower(index.name(NodeId(id as u32)), text);
                }
            }
        }
        Matcher { index, filter, now_s, text, folder_matches, owner_matches: owner_matches(index, filter) }
    }

    fn file(&self, id: u32, node: &Node) -> bool {
        let f = self.filter;
        let within = |range: Option<(i64, i64)>, seconds: u32| {
            range.is_none_or(|(from, to)| (from..=to).contains(&(seconds as i64 * 1000)))
        };
        node.kind() == NodeKind::File
            && !node.is_gone()
            && f.verdict.is_none_or(|v| self.index.verdict(id) == v)
            && f.category.is_none_or(|c| node.category() == c)
            && f.min_size.is_none_or(|min| node.disk_size >= min)
            && self.owner_matches.as_ref().is_none_or(|ok| ok[node.owner as usize])
            && f.age_band.is_none_or(|band| AgeBand::of(node.modified, self.now_s) == band)
            && within(f.created, node.created)
            && within(f.modified, node.modified)
            && f.file_type.as_ref().is_none_or(|t| extension(self.index.name(NodeId(id))).eq_ignore_ascii_case(t))
            && self.text.is_none_or(|t| {
                self.folder_matches[node.parent as usize] || contains_lower(self.index.name(NodeId(id)), t)
            })
    }
}

/// The part after the last dot. Empty for a dotfile, and for a "dot" that is punctuation
/// in a longer name rather than the start of an extension.
fn extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(dot) if dot > 0 => {
            let ext = &name[dot + 1..];
            if ext.len() > 16 || ext.contains(' ') { "" } else { ext }
        }
        _ => "",
    }
}

fn contains_lower(haystack: &str, needle_lower: &str) -> bool {
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let needle = needle_lower.as_bytes();
        haystack.as_bytes().windows(needle.len()).any(|window| window.eq_ignore_ascii_case(needle))
    } else {
        haystack.to_lowercase().contains(needle_lower)
    }
}

fn directed(ordering: Ordering, descending: bool) -> Ordering {
    if descending { ordering.reverse() } else { ordering }
}

/// Sorts in place. Equal rows keep scan order, so a page is the same every time it is asked for.
fn sort_items(index: &Index, ids: &mut Vec<NodeId>, sort: Sort, descending: bool, size: &(dyn Fn(NodeId) -> u64 + Sync)) {
    let nodes = index.nodes();
    // ponytail: names are ordered by their bytes with only A-Z folded to a-z; use a real
    // collation if accented names ever need to sort beside their plain letters.
    let lower = |id: NodeId| index.name(id).bytes().map(|byte| byte.to_ascii_lowercase());
    // Sorting small (key, id) pairs is much faster than chasing each id into the node list.
    // For a name the key is its first eight bytes, which settles most pairs on its own.
    let mut keyed: Vec<(u64, NodeId)> = ids
        .par_iter()
        .map(|&id| {
            let node = &nodes[id.0 as usize];
            let key = match sort {
                Sort::Size => size(id),
                Sort::Created => node.created as u64,
                Sort::Modified => node.modified as u64,
                Sort::Accessed => node.accessed as u64,
                Sort::ItemCount => index.item_count(id),
                Sort::Reclaimable => index.reclaimable(id),
                Sort::Name => {
                    let mut start = [0u8; 8];
                    for (slot, byte) in start.iter_mut().zip(lower(id)) {
                        *slot = byte;
                    }
                    u64::from_be_bytes(start)
                }
            };
            (key, id)
        })
        .collect();
    keyed.par_sort_unstable_by(|a, b| {
        let mut ordering = a.0.cmp(&b.0);
        if sort == Sort::Name && ordering.is_eq() {
            ordering = lower(a.1).skip(8).cmp(lower(b.1).skip(8));
        }
        directed(ordering, descending).then(a.1.cmp(&b.1))
    });
    *ids = keyed.into_iter().map(|(_, id)| id).collect();
}

fn wire_name<T: Serialize>(value: T) -> String {
    serde_json::to_value(value).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

fn groups(index: &Index, by: GroupBy, matcher: &Matcher, sort: Sort, descending: bool, now_s: i64) -> Vec<Row> {
    // Each file falls into a numbered slot; the slots get their names afterwards.
    let mut slots: HashMap<u32, (u64, u64)> = HashMap::new();
    let mut extensions: Vec<String> = Vec::new();
    let mut extension_slot: HashMap<String, u32> = HashMap::new();
    for (id, node) in index.nodes().iter().enumerate() {
        if !matcher.file(id as u32, node) {
            continue;
        }
        let slot = match by {
            GroupBy::Category => node.category().index() as u32,
            GroupBy::Owner => node.owner,
            GroupBy::AgeBand => AgeBand::of(node.modified, now_s) as u32,
            GroupBy::Verdict => index.verdict(id as u32) as u32,
            GroupBy::FileType => {
                let ext = extension(index.name(NodeId(id as u32))).to_ascii_lowercase();
                match extension_slot.get(&ext) {
                    Some(&slot) => slot,
                    None => {
                        extensions.push(ext.clone());
                        extension_slot.insert(ext, extensions.len() as u32 - 1);
                        extensions.len() as u32 - 1
                    }
                }
            }
        };
        let (bytes, count) = slots.entry(slot).or_default();
        *bytes += node.disk_size;
        *count += 1;
    }

    // Two owners can share a name (a program seen by name and by record), so merge by key.
    let mut by_key: HashMap<String, (String, u64, u64)> = HashMap::new();
    for (slot, (bytes, count)) in slots {
        let (key, label) = match by {
            GroupBy::Category => {
                let key = wire_name(Category::ALL[slot as usize]);
                (key.clone(), key)
            }
            GroupBy::AgeBand => {
                let key = wire_name(AgeBand::ALL[slot as usize]);
                (key.clone(), key)
            }
            GroupBy::Verdict => {
                let key = wire_name(Verdict::ALL[slot as usize]);
                (key.clone(), key)
            }
            GroupBy::Owner => match slot.checked_sub(1) {
                Some(i) => {
                    let name = index.owners()[i as usize].name.clone();
                    (name.clone(), name)
                }
                None => (String::new(), "Unknown".to_owned()),
            },
            GroupBy::FileType => {
                let ext = extensions[slot as usize].clone();
                let label = if ext.is_empty() { "No extension".to_owned() } else { format!(".{ext}") };
                (ext, label)
            }
        };
        let group = by_key.entry(key).or_insert((label, 0, 0));
        group.1 += bytes;
        group.2 += count;
    }

    let mut rows: Vec<(String, String, u64, u64)> =
        by_key.into_iter().map(|(key, (label, bytes, count))| (key, label, bytes, count)).collect();
    rows.sort_by(|a, b| {
        let ordering = match sort {
            Sort::Name => a.1.to_lowercase().cmp(&b.1.to_lowercase()),
            Sort::ItemCount => a.3.cmp(&b.3),
            _ => a.2.cmp(&b.2),
        };
        directed(ordering, descending).then_with(|| a.0.cmp(&b.0))
    });
    rows.into_iter().map(|(key, label, disk_size, count)| Row::Group { key, label, disk_size, count }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{Tree, dir, file, find, judged_index, project, ruled, sample_index};
    use crate::rules::RuleId;

    /// 2026-12-23, in Unix milliseconds.
    const NOW: i64 = 1_797_984_000_000;
    const DAY: i64 = 86_400_000;

    fn query(scope: Scope) -> Query {
        Query { scope, filter: Filter::default(), sort: Sort::Size, descending: true, offset: 0, limit: 100 }
    }

    fn run(index: &Index, q: &Query) -> Page {
        QueryEngine::new().run(index, q, NOW)
    }

    /// `(name, size)` of each item row.
    fn items(page: &Page) -> Vec<(String, u64)> {
        page.rows
            .iter()
            .map(|row| match row {
                Row::Item(info) => (info.name.clone(), info.disk_size),
                _ => panic!("expected an item row"),
            })
            .collect()
    }

    /// `(key, bytes, count)` of each group row, sorted by key.
    fn groups(page: &Page) -> Vec<(String, u64, u64)> {
        let mut out: Vec<_> = page
            .rows
            .iter()
            .map(|row| match row {
                Row::Group { key, disk_size, count, .. } => (key.clone(), *disk_size, *count),
                _ => panic!("expected a group row"),
            })
            .collect();
        out.sort();
        out
    }

    fn names(page: &Page) -> Vec<String> {
        items(page).into_iter().map(|(name, _)| name).collect()
    }

    #[test]
    fn what_grew_is_answered_from_the_scan_it_is_given() {
        use crate::snapshot::{Snapshot, Taken};
        const MB: u64 = 1 << 20;
        let scan = |video: u64, picture: u64| {
            let mut t = Tree::new(r"C:\", vec![]);
            t.list(r"C:\", vec![dir("films", 0), dir("photos", 0)]);
            t.list(r"C:\films", vec![file("a.mp4", 0, video * MB)]);
            t.list(r"C:\photos", vec![file("b.png", 0, picture * MB)]);
            t.finish(&[])
        };
        let taken = Taken { at_ms: 5, letter: 'C', label: String::new(), total: 1, elevated: false };
        let now = scan(500, 400);
        let mut engine = QueryEngine::new();
        assert!(!engine.compares_with(5));
        engine.compare_with(Snapshot::of(&scan(100, 200), taken));
        assert!(engine.compares_with(5));
        let grew = query(Scope::Grew { since: 5 });
        let rows = |page: Page| -> Vec<(String, Option<u64>, u64)> {
            page.rows
                .into_iter()
                .map(|row| match row {
                    Row::Grown(row) => (row.path, row.then.map(|then| then / MB), row.gain / MB),
                    _ => panic!("expected a folder that grew"),
                })
                .collect()
        };
        let films = (r"C:\films".to_string(), Some(100), 400);
        let page = engine.run(&now, &grew, NOW);
        assert_eq!(page.total, 2);
        assert_eq!(rows(page), [films.clone(), (r"C:\photos".to_string(), Some(200), 200)]);
        let filter = Filter { text: Some("FILM".into()), category: Some(Category::Videos), ..Filter::default() };
        assert_eq!(rows(engine.run(&now, &Query { filter, ..grew.clone() }, NOW)), [films]);
        // An answer about another earlier scan is never given.
        assert_eq!(engine.run(&now, &query(Scope::Grew { since: 6 }), NOW).total, 0);
    }

    #[test]
    fn projects_and_the_folders_of_one() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("fresh", 0), dir("stale", 0)]);
        for (path, ago) in [(r"C:\fresh", 5), (r"C:\stale", 200)] {
            t.list(path, vec![old(file("package.json", 0, 1), ago, 900), dir(".git", 0), dir("node_modules", 0), dir(".next", 0)]);
            t.list(&format!(r"{path}\node_modules"), vec![old(file("x.js", 0, 100 + ago as u64), 1, 1)]);
            t.list(&format!(r"{path}\.next"), vec![old(file("y.js", 0, 10), 1, 1)]);
        }
        let i = t.finish_at(&[], NOW);
        let rows = |idle_days: Option<u32>, text: Option<&str>| -> Vec<(String, u64, usize)> {
            let filter = Filter { text: text.map(str::to_owned), ..Filter::default() };
            run(&i, &Query { filter, ..query(Scope::Projects { idle_days }) })
                .rows
                .into_iter()
                .map(|row| match row {
                    Row::Project(row) => (row.path, row.frees, row.folders.len()),
                    _ => panic!("expected a project"),
                })
                .collect()
        };
        let (fresh, stale) = ((r"C:\fresh".to_string(), 115, 2), (r"C:\stale".to_string(), 310, 2));
        assert_eq!(rows(None, None), [stale.clone(), fresh.clone()]);
        assert_eq!(rows(Some(182), None), [stale]);
        assert_eq!(rows(None, Some("FRE")), [fresh]);
        let inside = run(&i, &query(Scope::ProjectFolders { project: find(&i, r"C:\stale") }));
        assert_eq!(names(&inside), ["node_modules", ".next"]);
        assert_eq!(run(&i, &query(Scope::ProjectFolders { project: NodeId(9_999) })).total, 0);
    }

    /// Untouched for a year, 100 bytes or more.
    fn untouched() -> Scope {
        Scope::Untouched { min_size: 100, days: 365 }
    }

    /// Changed and created that many days ago.
    fn old(entry: crate::winfs::RawEntry, changed: i64, created: i64) -> crate::winfs::RawEntry {
        crate::fixtures::aged(entry, NOW, changed, created)
    }

    #[test]
    fn untouched_lists_the_topmost_items_nothing_new_is_in() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![old(dir("films", 0), 500, 500), old(dir("work", 0), 500, 500), old(file("small.bin", 0, 99), 500, 500)]);
        t.list(r"C:\films", vec![old(dir("trip", 0), 500, 500), old(file("a.mp4", 0, 300), 500, 500)]);
        t.list(r"C:\films\trip", vec![old(file("b.mp4", 0, 200), 500, 500)]);
        t.list(r"C:\work", vec![old(dir("live", 0), 500, 500), old(dir("done", 0), 500, 500), old(file("big.iso", 0, 150), 400, 900)]);
        // One new file deep inside: not this folder, but its old siblings.
        t.list(r"C:\work\live", vec![old(dir("deep", 0), 500, 500)]);
        t.list(r"C:\work\live\deep", vec![old(file("new.txt", 0, 1), 3, 500), old(file("old.bin", 0, 110), 500, 500)]);
        t.list(r"C:\work\done", vec![old(file("c.bin", 0, 120), 366, 366)]);
        let i = t.finish_at(&[], NOW);
        let page = run(&i, &query(untouched()));
        let found: Vec<(String, u64)> = [("films", 500), ("big.iso", 150), ("done", 120), ("old.bin", 110)].map(|(n, s)| (n.to_string(), s)).into();
        assert_eq!(items(&page), found);
        let wider = Scope::Untouched { min_size: 0, days: 2 };
        assert_eq!(names(&run(&i, &query(wider))), ["films", "work", "small.bin"]);
        let filter = Filter { text: Some("ISO".into()), ..Filter::default() };
        assert_eq!(names(&run(&i, &Query { filter, ..query(untouched()) })), ["big.iso"]);
    }

    #[test]
    fn a_recent_copy_of_an_old_file_is_not_untouched() {
        let mut t = Tree::new(r"C:\", vec![]);
        let undated = file("undated.bin", 0, 500);
        t.list(r"C:\", vec![old(file("copied.mp4", 0, 500), 4000, 1), old(file("kept.mp4", 0, 500), 4000, 4000), undated]);
        assert_eq!(names(&run(&t.finish_at(&[], NOW), &query(untouched()))), ["kept.mp4"]);
    }

    #[test]
    fn untouched_leaves_out_what_must_be_kept_and_what_windows_refused() {
        let mut t = Tree::new(r"C:\", vec![ruled(r"C:\mix\app", RuleId::InstalledProgram), ruled(r"C:\Windows", RuleId::System)]);
        let folder = |name: &str| old(dir(name, 0), 500, 500);
        let big = |name: &str| old(file(name, 0, 500), 500, 500);
        t.list(r"C:\", vec![folder("mix"), folder("Windows"), folder("half")]);
        t.list(r"C:\Windows", vec![big("w.dll")]);
        t.list(r"C:\mix", vec![folder("app"), folder("own")]).list(r"C:\mix\app", vec![big("app.exe")]).list(r"C:\mix\own", vec![big("o.bin")]);
        t.list(r"C:\half", vec![folder("locked"), big("h.bin")]);
        let locked = t.dir_id(r"C:\half\locked");
        t.builder.mark_unreadable(locked);
        let mut i = t.finish_at(&[], NOW);
        let mut found = names(&run(&i, &query(untouched())));
        found.sort();
        assert_eq!(found, ["h.bin", "own"]);
        i.mark_gone(find(&i, r"C:\mix\own"));
        assert_eq!(names(&run(&i, &query(untouched()))), ["h.bin"]);
    }

    #[test]
    fn untouched_crosses_the_wire_in_camel_case() {
        let scope: Scope = serde_json::from_str(r#"{"kind":"untouched","minSize":7,"days":30}"#).unwrap();
        assert_eq!(scope, Scope::Untouched { min_size: 7, days: 30 });
    }

    #[test]
    fn children_sorted_by_size() {
        let i = sample_index(NOW);
        let page = run(&i, &query(Scope::Children { parent: i.root() }));
        assert_eq!(items(&page), vec![("media".to_string(), 850), ("code".to_string(), 101)]);
        assert_eq!(page.total, 2);
    }

    #[test]
    fn paging_reports_the_full_total() {
        let i = sample_index(NOW);
        let page = run(&i, &Query { offset: 2, limit: 2, ..query(Scope::Files) });
        assert_eq!(page.rows.len(), 2);
        assert_eq!(page.total, 5);
        assert_eq!(names(&page), vec!["index.js", "pic.png"]);
        assert!(run(&i, &Query { offset: 99, ..query(Scope::Files) }).rows.is_empty());
    }

    #[test]
    fn category_filter_in_children_scope() {
        let i = sample_index(NOW);
        let filter = Filter { category: Some(Category::Videos), ..Filter::default() };
        let page = run(&i, &Query { filter: filter.clone(), ..query(Scope::Children { parent: i.root() }) });
        assert_eq!(items(&page), vec![("media".to_string(), 800)]);
        // inside the folder only the videos are listed
        let media = find(&i, r"C:\media");
        let page = run(&i, &Query { filter, ..query(Scope::Children { parent: media }) });
        assert_eq!(names(&page), vec!["holiday.mp4", "old.mp4"]);
    }

    #[test]
    fn files_sorted_by_created_ascending() {
        let i = sample_index(NOW);
        let page = run(&i, &Query { sort: Sort::Created, descending: false, ..query(Scope::Files) });
        assert_eq!(names(&page), vec!["old.mp4", "index.js", "package.json", "pic.png", "holiday.mp4"]);
    }

    #[test]
    fn children_sorted_by_name_and_item_count() {
        let i = sample_index(NOW);
        let root = Scope::Children { parent: i.root() };
        let by_name = run(&i, &Query { sort: Sort::Name, descending: false, ..query(root.clone()) });
        assert_eq!(names(&by_name), vec!["code", "media"]);
        let by_count = run(&i, &Query { sort: Sort::ItemCount, ..query(root) });
        assert_eq!(names(&by_count), vec!["media", "code"]);
    }

    #[test]
    fn names_sort_without_regard_to_case() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![file("Beta.txt", 1, 1), file("alpha.txt", 2, 1), file("ALPHA2.txt", 3, 1), file("gamma.txt", 4, 1), file("Alpha.txt", 5, 1)]);
        let i = t.finish(&[]);
        let page = run(&i, &Query { sort: Sort::Name, descending: false, ..query(Scope::Files) });
        // equal names keep scan order
        assert_eq!(names(&page), vec!["alpha.txt", "Alpha.txt", "ALPHA2.txt", "Beta.txt", "gamma.txt"]);
        let page = run(&i, &Query { sort: Sort::Name, descending: true, ..query(Scope::Files) });
        assert_eq!(names(&page)[0], "gamma.txt");
    }

    #[test]
    fn groups_by_category_sum_to_total() {
        let i = sample_index(NOW);
        let page = run(&i, &query(Scope::Groups { by: GroupBy::Category }));
        assert_eq!(
            groups(&page),
            vec![("development".to_string(), 101, 2), ("images".to_string(), 50, 1), ("videos".to_string(), 800, 2)]
        );
        assert_eq!(groups(&page).iter().map(|g| g.1).sum::<u64>(), i.totals().disk_bytes);
        // largest first, as asked
        assert!(matches!(&page.rows[0], Row::Group { key, .. } if key == "videos"));
    }

    #[test]
    fn groups_by_file_type() {
        let i = sample_index(NOW);
        let g = groups(&run(&i, &query(Scope::Groups { by: GroupBy::FileType })));
        assert_eq!(
            g,
            vec![
                ("js".to_string(), 100, 1),
                ("json".to_string(), 1, 1),
                ("mp4".to_string(), 800, 2),
                ("png".to_string(), 50, 1)
            ]
        );
    }

    #[test]
    fn groups_by_age_band() {
        let i = sample_index(NOW);
        let g = groups(&run(&i, &query(Scope::Groups { by: GroupBy::AgeBand })));
        assert_eq!(
            g,
            vec![
                ("older".to_string(), 300, 1),
                ("oneToThreeYears".to_string(), 100, 1),
                ("thisMonth".to_string(), 501, 2),
                ("thisYear".to_string(), 50, 1)
            ]
        );
    }

    #[test]
    fn groups_by_owner() {
        let i = sample_index(NOW);
        let page = run(&i, &query(Scope::Groups { by: GroupBy::Owner }));
        assert_eq!(groups(&page), vec![("".to_string(), 850, 3), ("app".to_string(), 101, 2)]);
        let unknown = page.rows.iter().find(|r| matches!(r, Row::Group { key, .. } if key.is_empty())).unwrap();
        assert!(matches!(unknown, Row::Group { label, .. } if label == "Unknown"));
    }

    #[test]
    fn a_group_key_opens_the_group_as_a_filter() {
        let i = sample_index(NOW);
        let with = |filter: Filter| names(&run(&i, &Query { filter, ..query(Scope::Files) }));
        assert_eq!(with(Filter { owner: Some("app".into()), ..Filter::default() }), vec!["index.js", "package.json"]);
        assert_eq!(with(Filter { owner: Some(String::new()), ..Filter::default() }).len(), 3);
        assert_eq!(with(Filter { file_type: Some("mp4".into()), ..Filter::default() }), vec!["holiday.mp4", "old.mp4"]);
        assert_eq!(with(Filter { age_band: Some(AgeBand::Older), ..Filter::default() }), vec!["old.mp4"]);
        assert_eq!(with(Filter { category: Some(Category::Images), ..Filter::default() }), vec!["pic.png"]);
    }

    #[test]
    fn text_matches_a_folder_above() {
        let i = sample_index(NOW);
        let text = |t: &str| Filter { text: Some(t.into()), ..Filter::default() };
        assert_eq!(run(&i, &Query { filter: text("MEDIA"), ..query(Scope::Files) }).total, 3);
        assert_eq!(names(&run(&i, &Query { filter: text("holi"), ..query(Scope::Files) })), vec!["holiday.mp4"]);
        assert_eq!(run(&i, &Query { filter: text("node_modules"), ..query(Scope::Files) }).total, 1);
        assert_eq!(run(&i, &Query { filter: text("   "), ..query(Scope::Files) }).total, 5);
        // in a folder view the text matches the row's own name
        let root = Scope::Children { parent: i.root() };
        assert_eq!(names(&run(&i, &Query { filter: text("Cod"), ..query(root) })), vec!["code"]);
    }

    #[test]
    fn min_size_and_modified_range() {
        let i = sample_index(NOW);
        let big = Filter { min_size: Some(100), ..Filter::default() };
        assert_eq!(names(&run(&i, &Query { filter: big, ..query(Scope::Files) })), vec!["holiday.mp4", "old.mp4", "index.js"]);
        let recent = Filter { modified: Some((NOW - 30 * DAY, NOW)), ..Filter::default() };
        assert_eq!(names(&run(&i, &Query { filter: recent, ..query(Scope::Files) })), vec!["holiday.mp4", "package.json"]);
        let made = Filter { created: Some((NOW - 350 * DAY, NOW - 250 * DAY)), ..Filter::default() };
        assert_eq!(names(&run(&i, &Query { filter: made, ..query(Scope::Files) })), vec!["pic.png"]);
    }

    #[test]
    fn limit_is_capped_at_500() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", (0..600).map(|n| file(&format!("f{n}.bin"), n + 1, n)).collect());
        let i = t.finish(&[]);
        let page = run(&i, &Query { limit: 10_000, ..query(Scope::Files) });
        assert_eq!((page.rows.len(), page.total), (500, 600));
    }

    #[test]
    fn a_changed_query_is_not_answered_from_the_cache() {
        let i = sample_index(NOW);
        let mut engine = QueryEngine::new();
        let by_size = Query { limit: 1, ..query(Scope::Files) };
        assert_eq!(names(&engine.run(&i, &by_size, NOW)), vec!["holiday.mp4"]);
        assert_eq!(names(&engine.run(&i, &Query { offset: 1, ..by_size.clone() }, NOW)), vec!["old.mp4"]);
        let smallest = Query { descending: false, ..by_size };
        assert_eq!(names(&engine.run(&i, &smallest, NOW)), vec!["package.json"]);
    }

    fn roots(verdict: Verdict) -> Query {
        query(Scope::Roots { verdict })
    }

    fn with_verdict(verdict: Verdict) -> Filter {
        Filter { verdict: Some(verdict), ..Filter::default() }
    }

    #[test]
    fn roots_lists_only_the_topmost_safe_items() {
        let i = judged_index(NOW);
        let page = run(&i, &roots(Verdict::Safe));
        assert_eq!(items(&page), vec![("node_modules".to_string(), 100)], "not x or index.js inside it");
        assert_eq!(page.total, 1);
        assert_eq!(items(&run(&i, &roots(Verdict::Keep))), vec![("Windows".to_string(), 50)]);
    }

    #[test]
    fn roots_never_lists_the_scan_root() {
        let i = judged_index(NOW);
        for verdict in Verdict::ALL {
            for row in run(&i, &roots(verdict)).rows {
                assert!(matches!(row, Row::Item(info) if info.id != i.root() && info.verdict == verdict));
            }
        }
        // The root carries a verdict too. What is directly in it is the topmost that can be listed.
        assert_eq!(names(&run(&i, &roots(Verdict::Review))), vec!["media", "code", "j"]);

        // A safe folder scanned alone: its contents are listed, not nothing.
        let mut t = Tree::new(r"C:\store", vec![ruled(r"C:\store", RuleId::PackageCache)]);
        t.list(r"C:\store", vec![dir("a", 0), file("b", 0, 5)]).list(r"C:\store\a", vec![file("c", 0, 7)]);
        assert_eq!(names(&run(&t.finish(&[]), &roots(Verdict::Safe))), vec!["a", "b"]);
    }

    #[test]
    fn roots_respects_category_owner_and_text() {
        let i = judged_index(NOW);
        let with = |filter: Filter| run(&i, &Query { filter, ..roots(Verdict::Safe) }).total;
        let text = |t: &str| Filter { text: Some(t.into()), ..Filter::default() };
        assert_eq!(with(text("nope")), 0);
        assert_eq!(with(text("NODE_")), 1);
        assert_eq!(with(text("code")), 0, "the row's own name, not a folder above it");
        assert_eq!(with(Filter { owner: Some("app".into()), ..Filter::default() }), 1);
        assert_eq!(with(Filter { owner: Some("web".into()), ..Filter::default() }), 0);
        assert_eq!(with(Filter { category: Some(Category::Development), ..Filter::default() }), 1);
        assert_eq!(with(Filter { category: Some(Category::Videos), ..Filter::default() }), 0);
    }

    #[test]
    fn files_filter_by_verdict() {
        let i = judged_index(NOW);
        let with = |verdict| names(&run(&i, &Query { filter: with_verdict(verdict), ..query(Scope::Files) }));
        assert_eq!(with(Verdict::Safe), vec!["index.js"]);
        assert_eq!(with(Verdict::Keep), vec!["notepad.exe"]);
        assert_eq!(with(Verdict::Review), vec!["clip.mp4", "main.ts", "package.json", "pnpm-lock.yaml"]);
        // Groups honour it as well; a folder's own list does not.
        let page = run(&i, &Query { filter: with_verdict(Verdict::Safe), ..query(Scope::Groups { by: GroupBy::Category }) });
        assert_eq!(groups(&page), vec![("development".to_string(), 100, 1)]);
        let root = Scope::Children { parent: i.root() };
        assert_eq!(run(&i, &Query { filter: with_verdict(Verdict::Safe), ..query(root) }).total, 4);
    }

    #[test]
    fn groups_by_verdict_sum_to_the_total() {
        let i = judged_index(NOW);
        let page = run(&i, &query(Scope::Groups { by: GroupBy::Verdict }));
        assert_eq!(
            groups(&page),
            vec![("keep".to_string(), 50, 1), ("review".to_string(), 512, 4), ("safe".to_string(), 100, 1)]
        );
        assert_eq!(groups(&page).iter().map(|g| g.1).sum::<u64>(), i.totals().disk_bytes);
        assert!(matches!(&page.rows[0], Row::Group { key, label, .. } if key == "review" && label == "review"));
    }

    #[test]
    fn sorts_by_what_is_safe_to_free() {
        let i = judged_index(NOW);
        let q = Query { sort: Sort::Reclaimable, ..query(Scope::Children { parent: i.root() }) };
        assert_eq!(names(&run(&i, &q)), vec!["code", "Windows", "media", "j"], "then scan order");
        let q = Query { sort: Sort::Reclaimable, ..query(Scope::Files) };
        assert_eq!(names(&run(&i, &q))[0], "index.js");
    }

    /// Two projects, so one can go and the other stay.
    fn two_projects() -> Index {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", vec![dir("one", 0), dir("two", 0)]);
        project(&mut t, r"C:\one");
        project(&mut t, r"C:\two");
        t.finish(&[])
    }

    #[test]
    fn gone_items_are_left_out_of_every_scope() {
        let mut i = two_projects();
        let (one, node_modules) = (find(&i, r"C:\one"), find(&i, r"C:\one\node_modules"));
        let totals = |i: &Index| {
            [
                roots(Verdict::Safe),
                query(Scope::Children { parent: one }),
                query(Scope::Files),
                Query { filter: with_verdict(Verdict::Safe), ..query(Scope::Files) },
            ]
            .map(|q| run(i, &q).total)
        };
        assert_eq!(totals(&i), [2, 3, 6, 2]);
        assert!(!i.info(node_modules).unwrap().gone);

        i.mark_gone(node_modules);
        assert_eq!(totals(&i), [1, 2, 5, 1]);
        assert!(i.info(node_modules).unwrap().gone);
        assert!(i.info(find(&i, r"C:\one\node_modules\x\index.js")).unwrap().gone, "and everything in it");
        assert!(!i.info(one).unwrap().gone);
        let page = run(&i, &query(Scope::Groups { by: GroupBy::Owner }));
        assert_eq!(groups(&page), vec![("one".to_string(), 2, 2), ("two".to_string(), 102, 3)]);
        // Inside it there is nothing left to list.
        assert_eq!(run(&i, &query(Scope::Children { parent: node_modules })).total, 0);

        i.mark_back(node_modules);
        assert_eq!(totals(&i), [2, 3, 6, 2]);
        assert!(!i.info(find(&i, r"C:\one\node_modules\x\index.js")).unwrap().gone);
        i.mark_gone(NodeId(9_999)); // an id of another scan changes nothing
        assert_eq!(totals(&i), [2, 3, 6, 2]);
    }

    #[test]
    fn an_answer_from_before_a_move_is_not_given_again() {
        let mut i = two_projects();
        let node_modules = find(&i, r"C:\one\node_modules");
        let (mut engine, q) = (QueryEngine::new(), roots(Verdict::Safe));
        assert_eq!(engine.run(&i, &q, NOW).total, 2);
        i.mark_gone(node_modules);
        assert_eq!(engine.run(&i, &q, NOW).total, 1);
        i.mark_back(node_modules);
        assert_eq!(engine.run(&i, &q, NOW).total, 2);
    }

    #[test]
    fn unknown_folder_gives_an_empty_page() {
        let i = sample_index(NOW);
        let page = run(&i, &query(Scope::Children { parent: NodeId(9_999) }));
        assert_eq!((page.total, page.rows.len()), (0, 0));
    }

    #[test]
    fn the_wire_format_is_camel_case_and_tagged() {
        let q: Query = serde_json::from_str(
            r#"{"scope":{"kind":"children","parent":0},"sort":"itemCount","descending":true,"offset":0,"limit":50}"#,
        )
        .unwrap();
        assert_eq!(q.scope, Scope::Children { parent: NodeId(0) });
        assert_eq!(q.filter, Filter::default());
        let q: Query = serde_json::from_str(
            r#"{"scope":{"kind":"groups","by":"fileType"},"filter":{"fileType":"mp4","minSize":5,"ageBand":"oneToThreeYears","modified":[1,2]},"sort":"size","descending":false,"offset":0,"limit":1}"#,
        )
        .unwrap();
        assert_eq!(q.scope, Scope::Groups { by: GroupBy::FileType });
        assert_eq!(q.filter.modified, Some((1, 2)));
        assert_eq!(q.filter.age_band, Some(AgeBand::OneToThreeYears));
        let q: Query = serde_json::from_str(
            r#"{"scope":{"kind":"roots","verdict":"safe"},"filter":{"verdict":"keep"},"sort":"reclaimable","descending":true,"offset":0,"limit":1}"#,
        )
        .unwrap();
        assert_eq!((q.scope, q.sort), (Scope::Roots { verdict: Verdict::Safe }, Sort::Reclaimable));
        assert_eq!(q.filter.verdict, Some(Verdict::Keep));

        let i = sample_index(NOW);
        let item = serde_json::to_value(&run(&i, &query(Scope::Files)).rows[0]).unwrap();
        assert_eq!((item["row"].as_str(), item["kind"].as_str()), (Some("item"), Some("file")));
        assert_eq!(item["diskSize"], 500);
        let group = serde_json::to_value(&run(&i, &query(Scope::Groups { by: GroupBy::Category })).rows[0]).unwrap();
        assert_eq!((group["row"].as_str(), group["key"].as_str()), (Some("group"), Some("videos")));
        assert_eq!(group["diskSize"], 800);
    }

    #[test]
    #[ignore = "slow in a debug build: cargo test -p memoger-core --release query -- --ignored"]
    fn five_million_files_answer_within_a_second() {
        let mut t = Tree::new(r"C:\", vec![]);
        t.list(r"C:\", (0..50_000).map(|d| dir(&format!("d{d}"), 0)).collect());
        let mut id = 1u64;
        for d in 0..50_000 {
            let files = (0..100)
                .map(|f| {
                    id += 1;
                    file(&format!("file-{f}.bin"), id, id.wrapping_mul(2_654_435_761) % 1_000_000)
                })
                .collect();
            t.list(&format!(r"C:\d{d}"), files);
        }
        let i = t.finish(&[]);
        assert_eq!(i.totals().files, 5_000_000);

        let mut engine = QueryEngine::new();
        let q = Query { limit: 200, ..query(Scope::Files) };
        let started = std::time::Instant::now();
        let first = engine.run(&i, &q, NOW);
        let first_took = started.elapsed();
        let started = std::time::Instant::now();
        let second = engine.run(&i, &Query { offset: 200, ..q }, NOW);
        let second_took = started.elapsed();
        println!("first page {first_took:?}, second page {second_took:?}");
        assert_eq!((first.total, first.rows.len(), second.rows.len()), (5_000_000, 200, 200));
        assert!(first_took.as_millis() < 1_000, "first page took {first_took:?}");
        assert!(second_took.as_millis() < 50, "second page took {second_took:?}");

        // Names are the slowest thing to sort by: they are compared as text, not as numbers.
        let started = std::time::Instant::now();
        let by_name = engine.run(&i, &Query { sort: Sort::Name, descending: false, limit: 200, ..query(Scope::Files) }, NOW);
        let name_took = started.elapsed();
        println!("by name {name_took:?}");
        assert_eq!(names(&by_name)[0], "file-0.bin");
        assert!(name_took.as_millis() < 1_000, "sorting by name took {name_took:?}");
    }
}
