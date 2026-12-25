//! Saved scans, and what grew since one of them.
//!
//! After a whole-drive scan the paths and sizes of its larger folders are kept in the app's own
//! data folder: one small file per drive and day, the latest twelve per drive. Nothing else
//! about the drive is saved, and nothing is sent anywhere.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::index::{Index, NodeId, NodeKind};
use crate::rules::RuleId;
use crate::winfs::local_day;

/// Folders smaller than this are not saved.
const SMALLEST: u64 = 10 << 20;
/// A folder that gained less than this did not grow.
const GAIN: u64 = 100 << 20;
/// How many saved scans of one drive are kept.
const KEPT: usize = 12;

/// Which scan a saved one is. Two are compared only when all but the time is the same:
/// another disk, a resized one, or one read with other rights would show growth that is none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Taken {
    pub at_ms: i64,
    pub letter: char,
    pub label: String,
    pub total: u64,
    /// The scan ran as administrator, which reads more folders.
    pub elevated: bool,
}

impl Taken {
    fn is_like(&self, other: &Taken) -> bool {
        Taken { at_ms: other.at_ms, ..self.clone() } == *other
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub of: Taken,
    /// Each folder: the place in this list of the folder around it, its name, its size on disk.
    /// The first is the drive itself, and a folder comes after the one around it.
    folders: Vec<(u32, String, u64)>,
}

impl Snapshot {
    /// What is worth keeping of a finished scan. The holding area is left out: what was moved
    /// there did not grow.
    pub fn of(index: &Index, of: Taken) -> Snapshot {
        let mut folders = Vec::new();
        let mut walk = vec![(index.root(), 0u32)];
        while let Some((id, around)) = walk.pop() {
            let Some(info) = index.info(id) else { continue };
            let at = folders.len() as u32;
            let name = if at == 0 { String::new() } else { info.name };
            folders.push((around, name, info.disk_size));
            walk.extend(counted_folders(index, id, SMALLEST).map(|child| (child, at)));
        }
        Snapshot { of, folders }
    }

    /// Every folder but the first hangs under one that comes before it.
    fn is_sound(&self) -> bool {
        !self.folders.is_empty() && self.folders.iter().enumerate().skip(1).all(|(at, folder)| (folder.0 as usize) < at)
    }
}

/// The folders directly in `id` that take at least `bytes`, without the holding area.
fn counted_folders(index: &Index, id: NodeId, bytes: u64) -> impl Iterator<Item = NodeId> {
    index.children(id).iter().copied().filter(move |&child| {
        let node = &index.nodes()[child.0 as usize];
        node.kind() == NodeKind::Dir && node.disk_size >= bytes && index.rule(child) != Some(RuleId::HoldingArea)
    })
}

/// A folder that takes more space than it did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grown {
    pub id: NodeId,
    /// Its size in the earlier scan. `None` when it was not there, or was under 10 MB.
    pub then: Option<u64>,
    pub gain: u64,
}

/// The folders that gained 100 MB or more since `old`, largest gain first. A folder inside that
/// explains 80% or more of the gain is listed instead of the one around it, and so is whatever
/// else in there gained that much. The drive itself is
/// never listed.
pub fn grew(index: &Index, old: &Snapshot) -> Vec<Grown> {
    let mut before: HashMap<(u32, String), (u32, u64)> = HashMap::new();
    for (at, (around, name, bytes)) in old.folders.iter().enumerate().skip(1) {
        before.insert((*around, name.to_lowercase()), (at as u32, *bytes));
    }
    // The folders in `id` that are at least as big as the smallest gain, each with its place in
    // the earlier scan and what it gained. No other can have grown enough.
    let within = |id: NodeId, was: Option<u32>| -> Vec<(Option<u32>, Grown, i128)> {
        counted_folders(index, id, GAIN)
            .filter_map(|child| {
                let info = index.info(child).filter(|info| !info.gone)?;
                let found = was.and_then(|was| before.get(&(was, info.name.to_lowercase())));
                let then = found.map(|(_, bytes)| *bytes);
                let gain = info.disk_size as i128 - then.unwrap_or(0) as i128;
                Some((found.map(|(at, _)| *at), Grown { id: child, then, gain: gain.max(0) as u64 }, gain))
            })
            .collect()
    };
    let mut grown = Vec::new();
    let mut walk = within(index.root(), Some(0));
    while let Some((was, folder, gain)) = walk.pop() {
        let mut inside = within(folder.id, was);
        if gain >= GAIN as i128 && !inside.iter().any(|(_, _, part)| part * 10 >= gain * 8) {
            grown.push(folder);
            inside.clear();
        }
        walk.extend(inside);
    }
    grown.sort_by(|a, b| b.gain.cmp(&a.gain).then(a.id.cmp(&b.id)));
    grown
}

/// `C-2026-12-25.json`, or `C-2026-12-25-admin.json`: one per drive, day and set of rights.
fn file_name(of: &Taken) -> io::Result<String> {
    let rights = if of.elevated { "-admin" } else { "" };
    Ok(format!("{}-{}{rights}.json", of.letter, local_day(of.at_ms)?))
}

/// The saved scans of a drive, oldest first. Files that are not named like one are not ours.
fn files_of(dir: &Path, letter: char) -> io::Result<Vec<PathBuf>> {
    let ours = |name: &str| {
        let date = name.strip_prefix(letter).and_then(|rest| rest.strip_prefix('-')).and_then(|rest| rest.strip_suffix(".json"));
        let date = date.map(|date| date.strip_suffix("-admin").unwrap_or(date));
        date.is_some_and(|date| date.len() == 10 && date.bytes().all(|byte| byte.is_ascii_digit() || byte == b'-'))
    };
    let mut files: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.file_name().and_then(|name| name.to_str()).is_some_and(ours))
        .collect();
    files.sort();
    Ok(files)
}

/// Keeps a scan in `dir`, which is made if need be. It replaces the one of the same day, and
/// the drive's oldest go once there are more than twelve.
pub fn save(dir: &Path, snapshot: &Snapshot) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let file = dir.join(file_name(&snapshot.of)?);
    // Written whole under another name first: a crash never leaves half a scan.
    let unfinished = file.with_extension("tmp");
    fs::write(&unfinished, serde_json::to_vec(snapshot)?)?;
    fs::rename(&unfinished, &file)?;
    let files = files_of(dir, snapshot.of.letter)?;
    for old in &files[..files.len().saturating_sub(KEPT)] {
        fs::remove_file(old)?;
    }
    Ok(())
}

/// Every sound saved scan that `now` can be compared with. A damaged file is passed over.
fn comparable(dir: &Path, now: &Taken) -> impl Iterator<Item = Snapshot> {
    let read = |file: PathBuf| serde_json::from_slice::<Snapshot>(&fs::read(file).ok()?).ok();
    files_of(dir, now.letter)
        .unwrap_or_default()
        .into_iter()
        .filter_map(read)
        .filter(|old| old.is_sound() && old.of.is_like(now) && old.of.at_ms < now.at_ms)
}

/// When the scans that `now` can be compared with were taken, newest first.
pub fn earlier(dir: &Path, now: &Taken) -> Vec<i64> {
    let mut times: Vec<i64> = comparable(dir, now).map(|old| old.of.at_ms).collect();
    times.sort_unstable_by(|a, b| b.cmp(a));
    times
}

/// The one of `earlier` taken at `at_ms`.
pub fn load(dir: &Path, now: &Taken, at_ms: i64) -> Option<Snapshot> {
    comparable(dir, now).find(|old| old.of.at_ms == at_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{Tree, dir, file, find, ruled};
    use crate::index::Index;
    use crate::rules::RuleId;

    const MB: u64 = 1 << 20;
    const DAY: i64 = 86_400_000;
    /// Noon, so a day more or less is another date in every time zone.
    const NOON: i64 = 1_798_200_000_000;

    fn taken(at_ms: i64) -> Taken {
        Taken { at_ms, letter: 'C', label: "Main".into(), total: 1000 * MB, elevated: false }
    }

    /// A drive whose folders hold one file each, by path and megabytes.
    fn drive(files: &[(&str, u64)]) -> Index {
        let mut t = Tree::new(r"C:\", vec![ruled(r"C:\Memoger Holding", RuleId::HoldingArea)]);
        let mut below: std::collections::BTreeMap<String, Vec<(String, Option<u64>)>> = Default::default();
        for (path, mb) in files {
            let mut at = r"C:\".to_owned();
            for part in path.split('\\') {
                let list = below.entry(at.clone()).or_default();
                if !list.iter().any(|(name, _)| name == part) {
                    list.push((part.to_owned(), None));
                }
                at = format!(r"{}\{part}", at.trim_end_matches('\\'));
            }
            below.entry(at).or_default().push(("data.bin".to_owned(), Some(*mb)));
        }
        for (path, entries) in &below {
            t.list(path, entries.iter().map(|(name, mb)| mb.map_or_else(|| dir(name, 0), |mb| file(name, 0, mb * MB))).collect());
        }
        t.finish(&[])
    }

    fn grown(before: &[(&str, u64)], after: &[(&str, u64)]) -> Vec<(String, Option<u64>, u64)> {
        let now = drive(after);
        let rows = grew(&now, &Snapshot::of(&drive(before), taken(NOON)));
        rows.iter()
            .map(|row| {
                let path = now.path(row.id).unwrap().to_string_lossy().into_owned();
                (path, row.then.map(|bytes| bytes / MB), row.gain / MB)
            })
            .collect()
    }

    #[test]
    fn growth_is_listed_at_the_inner_folder_that_explains_it() {
        let rows = grown(&[(r"a\b\c", 50), (r"a\d", 20)], &[(r"a\b\c", 450), (r"a\d", 60)]);
        assert_eq!(rows, [(r"C:\a\b\c".to_string(), Some(50), 400)]);
    }

    #[test]
    fn what_else_grew_beside_the_folder_that_explains_most_is_listed_too() {
        let rows = grown(&[(r"a\b", 1000), (r"a\c", 1000)], &[(r"a\b", 86_000), (r"a\c", 16_000)]);
        assert_eq!(rows, [(r"C:\a\b".to_string(), Some(1000), 85_000), (r"C:\a\c".to_string(), Some(1000), 15_000)]);
    }

    #[test]
    fn growth_split_over_several_folders_lists_the_outer_one() {
        let rows = grown(&[(r"a\b", 50), (r"a\c", 50)], &[(r"a\b", 250), (r"a\c", 250)]);
        assert_eq!(rows, [(r"C:\a".to_string(), Some(100), 400)]);
    }

    #[test]
    fn the_drive_itself_is_never_listed() {
        let rows = grown(&[("a", 50), ("b", 50)], &[("a", 250), ("b", 350)]);
        assert_eq!(rows, [(r"C:\b".to_string(), Some(50), 300), (r"C:\a".to_string(), Some(50), 200)]);
    }

    #[test]
    fn a_folder_missing_from_the_old_scan_counts_as_new() {
        assert_eq!(grown(&[("a", 50)], &[("a", 50), ("fresh", 100)]), [(r"C:\fresh".to_string(), None, 100)]);
        // Folders under 10 MB are not saved: one that was tiny is new too.
        assert_eq!(grown(&[("tiny", 9)], &[("tiny", 150)]), [(r"C:\tiny".to_string(), None, 150)]);
    }

    #[test]
    fn less_than_100_mb_is_not_growth_and_neither_is_shrinking() {
        assert_eq!(grown(&[("a", 50), ("b", 500)], &[("a", 149), ("b", 20)]), []);
    }

    #[test]
    fn growth_inside_a_folder_that_shrank_elsewhere_still_shows() {
        let rows = grown(&[(r"a\up", 50), (r"a\down", 900)], &[(r"a\up", 350), (r"a\down", 20)]);
        assert_eq!(rows, [(r"C:\a\up".to_string(), Some(50), 300)]);
    }

    #[test]
    fn letter_case_does_not_make_a_folder_new() {
        assert_eq!(grown(&[("Media", 50)], &[("media", 250)]), [(r"C:\media".to_string(), Some(50), 200)]);
    }

    #[test]
    fn the_holding_area_is_left_out() {
        assert_eq!(grown(&[("a", 500)], &[("a", 20), (r"Memoger Holding\items", 480)]), []);
        let saved = Snapshot::of(&drive(&[(r"Memoger Holding\items", 480)]), taken(NOON));
        assert!(!serde_json::to_string(&saved).unwrap().contains("Memoger Holding"));
    }

    #[test]
    fn what_was_moved_away_since_the_scan_is_not_listed() {
        let mut now = drive(&[("a", 300)]);
        now.mark_gone(find(&now, r"C:\a"));
        assert!(grew(&now, &Snapshot::of(&drive(&[]), taken(NOON))).is_empty());
    }

    fn snap(at_ms: i64) -> Snapshot {
        Snapshot::of(&drive(&[("a", 50)]), taken(at_ms))
    }

    fn files_in(dir: &std::path::Path) -> usize {
        std::fs::read_dir(dir).unwrap().count()
    }

    #[test]
    fn a_saved_scan_reads_back_as_it_was() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("scans"); // made when first needed
        save(&dir, &snap(NOON)).unwrap();
        let later = taken(NOON + DAY);
        assert_eq!(earlier(&dir, &later), [NOON]);
        assert_eq!(load(&dir, &later, NOON), Some(snap(NOON)));
        assert_eq!(load(&dir, &later, NOON + 1), None);
        assert_eq!(files_in(&dir), 1, "no temporary file is left");
    }

    #[test]
    fn a_second_scan_on_one_day_replaces_the_first() {
        let t = tempfile::tempdir().unwrap();
        save(t.path(), &snap(NOON)).unwrap();
        save(t.path(), &snap(NOON + 60_000)).unwrap();
        assert_eq!(files_in(t.path()), 1);
        assert_eq!(earlier(t.path(), &taken(NOON + DAY)), [NOON + 60_000]);
        // The scan on screen is not an earlier one.
        assert!(earlier(t.path(), &taken(NOON + 60_000)).is_empty());
    }

    #[test]
    fn the_thirteenth_scan_drops_the_oldest_of_its_drive() {
        let t = tempfile::tempdir().unwrap();
        let other = Snapshot { of: Taken { letter: 'D', ..taken(NOON - DAY) }, ..snap(0) };
        save(t.path(), &other).unwrap();
        for day in 0..13 {
            save(t.path(), &snap(NOON + day * DAY)).unwrap();
        }
        let left = earlier(t.path(), &taken(NOON + 13 * DAY));
        assert_eq!((left.len(), left[0], left[11]), (12, NOON + 12 * DAY, NOON + DAY), "newest first");
        assert_eq!(files_in(t.path()), 13, "the other drive's scan stays");
    }

    #[test]
    fn only_like_is_compared_with_like() {
        let t = tempfile::tempdir().unwrap();
        save(t.path(), &snap(NOON)).unwrap();
        let now = taken(NOON + DAY);
        for unlike in [
            Taken { letter: 'D', ..now.clone() },
            Taken { label: "Other".into(), ..now.clone() },
            Taken { total: 1, ..now.clone() },
            Taken { elevated: true, ..now.clone() },
        ] {
            assert!(earlier(t.path(), &unlike).is_empty(), "{unlike:?}");
            assert_eq!(load(t.path(), &unlike, NOON), None);
        }
    }

    #[test]
    fn a_look_as_administrator_does_not_replace_the_days_scan() {
        let t = tempfile::tempdir().unwrap();
        save(t.path(), &snap(NOON)).unwrap();
        save(t.path(), &Snapshot { of: Taken { elevated: true, ..taken(NOON + 1) }, ..snap(0) }).unwrap();
        assert_eq!(earlier(t.path(), &taken(NOON + DAY)), [NOON]);
    }

    #[test]
    fn a_damaged_file_is_skipped() {
        let t = tempfile::tempdir().unwrap();
        save(t.path(), &snap(NOON)).unwrap();
        save(t.path(), &snap(NOON + DAY)).unwrap();
        let newest = std::fs::read_dir(t.path()).unwrap().map(|e| e.unwrap().path()).max().unwrap();
        let text = std::fs::read(&newest).unwrap();
        std::fs::write(&newest, &text[..text.len() / 2]).unwrap();
        std::fs::write(t.path().join("notes.txt"), "not mine").unwrap();
        assert_eq!(earlier(t.path(), &taken(NOON + 2 * DAY)), [NOON]);
        // A parent that comes after its child, or is not there, is damage too.
        let odd = r#"{"of":{"atMs":5,"letter":"C","label":"Main","total":1048576000,"elevated":false},"folders":[[0,"",5],[7,"x",5]]}"#;
        std::fs::write(&newest, odd).unwrap();
        assert_eq!(earlier(t.path(), &taken(NOON + 2 * DAY)), [NOON]);
        // Other files in the folder are never deleted.
        for day in 0..14 {
            save(t.path(), &snap(NOON + day * DAY)).unwrap();
        }
        assert!(t.path().join("notes.txt").exists());
    }

    #[test]
    fn a_place_that_cannot_be_written_is_an_error() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("scans"), "a file").unwrap();
        assert!(save(&t.path().join("scans"), &snap(NOON)).is_err());
    }
}
