//! Memoger's holding area: where removed items wait until they are put back or deleted for good.
//!
//! It is a folder on the same drive as the items, so moving one in or out is a rename: instant,
//! whole or not at all, and never a copy. A journal says what was moved from where. Each line
//! is on the disk before the step it announces, so an interrupted run is settled from the
//! journal and from what is really there, by `open`.
//!
//! What is held:   `<folder>\items\<id>\<the item's own name>`
// ponytail: one Memoger at a time; two running at once could interleave journal lines. Lock the
// journal if a second window is ever allowed
// ponytail: the journal only grows, by a few hundred bytes per removal; rewrite it without the
// finished items if it ever gets slow to read

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf, Prefix};

use serde::{Deserialize, Serialize};

use crate::rules::Verdict;
use crate::winfs::{create_private_dir, literal, owned_by_me, rename_no_replace};
use crate::zone::HOLDING_DIR;

const README: &str = "This folder belongs to Memoger. It holds things you removed with Memoger so that they can be \
put back. Do not rename, move or edit anything in here. To put something back, or to delete these for good, open \
Memoger and choose Holding area.\r\n";

const DISK_FULL: i32 = 112;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldItem {
    pub id: u64,
    pub name: String,
    /// The full path it was taken from, for display.
    pub from: String,
    pub is_dir: bool,
    pub removed_ms: i64,
    /// Size on disk, and what deleting it for good frees, as worked out when it was removed.
    pub size: u64,
    pub frees: u64,
    pub verdict: Verdict,
    pub reason: String,
}

pub struct NewItem<'a> {
    pub from: &'a Path,
    pub is_dir: bool,
    pub size: u64,
    pub frees: u64,
    pub verdict: Verdict,
    pub reason: &'a str,
}

/// How something an interrupted run left behind was settled.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SettledAs {
    /// It is still where it was.
    NeverMoved,
    /// It is in the holding area.
    WasMoved,
    /// The owner had confirmed deleting it for good; that is now done.
    FinishedDeleting,
    /// It is in neither place: something else deleted or moved it.
    Missing,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settled {
    pub id: u64,
    pub name: String,
    pub what: SettledAs,
}

#[derive(Debug)]
pub enum HoldError {
    /// Windows refused the move: something inside is in use, or permission is missing.
    InUse(io::Error),
    /// Something already exists where the item would go.
    Exists,
    NotSameDrive,
    /// The item, or the held copy, is not there.
    Gone,
    /// The holding folder is a link, is not a folder, or belongs to another account:
    /// Memoger will not use it.
    NotOurs,
    UnknownId,
    Io(io::Error),
}

/// The words the owner sees.
impl std::fmt::Display for HoldError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            HoldError::InUse(_) => {
                "Windows would not let it move: a program is using something inside it, or permission is missing."
            }
            HoldError::Exists => "Something already exists where it would go.",
            HoldError::NotSameDrive => "It is not on the same drive as the holding area.",
            HoldError::Gone => "It is no longer there.",
            HoldError::NotOurs => {
                "The holding folder on this drive is a link or was made by another account, so Memoger will not use it."
            }
            HoldError::UnknownId => "Memoger has no record of that item.",
            HoldError::Io(error) => return error.fmt(f),
        })
    }
}

impl From<io::Error> for HoldError {
    fn from(error: io::Error) -> Self {
        match error.raw_os_error() {
            // Access denied, sharing and lock violations, a mapped section, and a folder that
            // still holds a file someone has open.
            Some(5 | 32 | 33 | 1224 | 145) => HoldError::InUse(error),
            Some(80 | 183) => HoldError::Exists,
            Some(17) => HoldError::NotSameDrive,
            Some(2 | 3) => HoldError::Gone,
            _ => HoldError::Io(error),
        }
    }
}

/// One line of the journal.
#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Line {
    Intent {
        id: u64,
        from: String,
        /// The path as UTF-16, only when `from` cannot hold it exactly.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_wide: Option<Vec<u16>>,
        is_dir: bool,
        at: i64,
        size: u64,
        frees: u64,
        verdict: Verdict,
        reason: String,
    },
    Moved { id: u64, at: i64 },
    Failed { id: u64, at: i64, why: String },
    Restored { id: u64, at: i64 },
    Emptying { id: u64, at: i64 },
    Emptied { id: u64, at: i64 },
    Missing { id: u64, at: i64 },
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Intended,
    Held,
    Emptying,
    Done,
}

/// What the journal says about one item.
struct Record {
    item: HeldItem,
    /// Exactly where it came from.
    from: PathBuf,
    state: State,
}

pub struct Holding {
    folder: PathBuf,
}

impl Holding {
    /// `<letter>:\Memoger Holding`. Creates nothing.
    pub fn for_drive(letter: char) -> Holding {
        Holding::at(format!(r"{}:\{HOLDING_DIR}", letter.to_ascii_uppercase()).into())
    }

    pub fn at(folder: PathBuf) -> Holding {
        Holding { folder }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn journal_path(&self) -> PathBuf {
        self.folder.join("journal.jsonl")
    }

    pub fn item_path(&self, id: u64) -> PathBuf {
        self.items().join(id.to_string())
    }

    fn items(&self) -> PathBuf {
        self.folder.join("items")
    }

    /// Where the item itself is while it is held.
    fn held_at(&self, record: &Record) -> PathBuf {
        self.item_path(record.item.id).join(record.from.file_name().unwrap_or_default())
    }

    /// What is held now, after settling anything an interrupted run left. A holding folder
    /// that does not exist holds nothing and is not created.
    pub fn open(&self, now_ms: i64) -> Result<(Vec<HeldItem>, Vec<Settled>), HoldError> {
        let (mut held, mut settled) = (Vec::new(), Vec::new());
        if !self.is_there()? {
            return Ok((held, settled));
        }
        for (id, record) in self.read()? {
            let in_place = is_there(&self.held_at(&record));
            // A line that cannot be written now (the drive is full) is not lost: the same
            // facts settle the same way next time.
            let (line, what) = match record.state {
                State::Done => continue,
                State::Held if in_place => {
                    held.push(record.item);
                    continue;
                }
                // It was put back, and the record of that is what is missing: the folder that
                // held it is still there, empty.
                State::Held if is_there(&self.item_path(id)) && is_there(&record.from) => (Line::Restored { id, at: now_ms }, None),
                State::Held => (Line::Missing { id, at: now_ms }, Some(SettledAs::Missing)),
                State::Intended if in_place => {
                    held.push(record.item.clone());
                    (Line::Moved { id, at: now_ms }, Some(SettledAs::WasMoved))
                }
                State::Intended if is_there(&record.from) => {
                    let why = "interrupted before the move".to_owned();
                    (Line::Failed { id, at: now_ms, why }, Some(SettledAs::NeverMoved))
                }
                State::Intended => (Line::Missing { id, at: now_ms }, Some(SettledAs::Missing)),
                // Already confirmed by the owner. What is still in use is tried again next time.
                State::Emptying if self.delete(id).is_ok() => (Line::Emptied { id, at: now_ms }, Some(SettledAs::FinishedDeleting)),
                State::Emptying => continue,
            };
            if self.append(&line).is_ok() && !in_place {
                // Only ever an empty folder: `remove_dir` refuses any other.
                let _ = fs::remove_dir(self.item_path(id));
            }
            settled.extend(what.map(|what| Settled { id, name: record.item.name, what }));
        }
        Ok((held, settled))
    }

    /// What is held now, without settling anything: nothing is written, put back or deleted.
    pub fn look(&self) -> Result<Vec<HeldItem>, HoldError> {
        if !self.is_there()? {
            return Ok(Vec::new());
        }
        let held = self.read()?.into_values().filter(|record| {
            matches!(record.state, State::Held | State::Intended) && is_there(&self.held_at(record))
        });
        Ok(held.map(|record| record.item).collect())
    }

    /// What is in the holding area without a record that says so, because the journal was damaged
    /// or deleted: Memoger cannot put these back, and must not pass over them.
    pub fn strays(&self) -> Result<Vec<PathBuf>, HoldError> {
        let mut strays = Vec::new();
        if !self.is_there()? || !is_there(&self.items()) {
            return Ok(strays);
        }
        let records = self.read()?;
        for entry in fs::read_dir(self.items())? {
            let entry = entry?;
            let id = entry.file_name().to_str().and_then(|name| name.parse::<u64>().ok());
            if id.and_then(|id| records.get(&id)).is_some_and(|record| record.state != State::Done) {
                continue;
            }
            if entry.file_type()?.is_dir() {
                for inside in fs::read_dir(entry.path())? {
                    strays.push(inside?.path());
                }
            } else {
                strays.push(entry.path());
            }
        }
        strays.sort();
        Ok(strays)
    }

    /// Records the item, then renames it to `items\<id>\<its own name>`.
    pub fn hold(&self, item: NewItem<'_>, now_ms: i64) -> Result<HeldItem, HoldError> {
        let name = item.from.file_name().ok_or(HoldError::Gone)?;
        let found = fs::symlink_metadata(literal(item.from)?)?;
        if found.is_symlink() || found.is_dir() != item.is_dir {
            return Err(HoldError::Io(io::Error::other("It is not the same kind of thing as when it was scanned.")));
        }
        self.make_ready()?;
        let mut id = self.read()?.keys().next_back().map_or(1, |last| last + 1);
        while let Err(error) = fs::create_dir(self.item_path(id)) {
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(error.into());
            }
            id += 1;
        }
        let held = HeldItem {
            id,
            name: name.to_string_lossy().into_owned(),
            from: item.from.to_string_lossy().into_owned(),
            is_dir: item.is_dir,
            removed_ms: now_ms,
            size: item.size,
            frees: item.frees,
            verdict: item.verdict,
            reason: item.reason.to_owned(),
        };
        let intent = Line::Intent {
            id,
            from: held.from.clone(),
            from_wide: item.from.to_str().is_none().then(|| item.from.as_os_str().encode_wide().collect()),
            is_dir: held.is_dir,
            at: now_ms,
            size: held.size,
            frees: held.frees,
            verdict: held.verdict,
            reason: held.reason.clone(),
        };
        // Nothing moves unless the record of it is on the disk.
        if let Err(error) = self.append(&intent) {
            let _ = fs::remove_dir(self.item_path(id));
            return Err(HoldError::Io(error));
        }
        if let Err(error) = rename_no_replace(item.from, &self.item_path(id).join(name)) {
            let _ = fs::remove_dir(self.item_path(id));
            // Should this line fail too, `open` finds the item where it was and says so.
            let _ = self.append(&Line::Failed { id, at: now_ms, why: error.to_string() });
            return Err(error.into());
        }
        // It is held from here on. Should this line fail, `open` finds the item and writes it.
        let _ = self.append(&Line::Moved { id, at: now_ms });
        Ok(held)
    }

    /// Renames it back to where it came from, recreating missing folders above. Returns that path.
    pub fn restore(&self, id: u64, now_ms: i64) -> Result<PathBuf, HoldError> {
        let record = self.held(id)?;
        if !self.may_go_back_to(&record.from) {
            return Err(HoldError::Io(io::Error::other("The journal names a place this item cannot have come from.")));
        }
        if let Some(above) = record.from.parent() {
            fs::create_dir_all(literal(above)?).map_err(HoldError::Io)?;
        }
        rename_no_replace(&self.held_at(&record), &record.from)?;
        // Should this line fail, the empty folder stays and tells `open` what happened.
        if self.append(&Line::Restored { id, at: now_ms }).is_ok() {
            let _ = fs::remove_dir(self.item_path(id));
        }
        Ok(record.from)
    }

    /// Deletes the held item for good.
    pub fn empty(&self, id: u64, now_ms: i64) -> Result<(), HoldError> {
        self.held(id)?;
        match self.append(&Line::Emptying { id, at: now_ms }) {
            // A drive with no room for one more line is exactly when this has to work.
            Err(error) if error.raw_os_error() != Some(DISK_FULL) => return Err(HoldError::Io(error)),
            _ => {}
        }
        self.delete(id)?;
        // Should this line fail, `open` finds nothing left to delete and writes it.
        let _ = self.append(&Line::Emptied { id, at: now_ms });
        Ok(())
    }

    /// The record of an item that is held now.
    fn held(&self, id: u64) -> Result<Record, HoldError> {
        if !self.is_there()? {
            return Err(HoldError::UnknownId);
        }
        self.read()?.remove(&id).filter(|record| record.state == State::Held).ok_or(HoldError::UnknownId)
    }

    /// Deletes `items\<id>`. The path comes from the number alone, never from the journal's
    /// text, and links inside are removed, not followed.
    fn delete(&self, id: u64) -> Result<(), HoldError> {
        match fs::remove_dir_all(literal(&self.item_path(id))?) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    /// An absolute path on the holding folder's own drive, with no `..` in it.
    fn may_go_back_to(&self, from: &Path) -> bool {
        let drive = |path: &Path| match path.components().next() {
            Some(Component::Prefix(prefix)) => match prefix.kind() {
                Prefix::Disk(letter) => Some(letter.to_ascii_uppercase()),
                _ => None,
            },
            _ => None,
        };
        from.is_absolute()
            && drive(from).is_some()
            && drive(from) == drive(&self.folder)
            && !from.components().any(|part| part == Component::ParentDir)
    }

    /// False when there is no holding folder yet. `NotOurs` when what is there is not a real
    /// folder of this account, or its `items` is not a real folder.
    fn is_there(&self) -> Result<bool, HoldError> {
        let is_folder = |path: &Path| match fs::symlink_metadata(path) {
            Ok(found) if found.is_dir() && !found.is_symlink() => Ok(true),
            Ok(_) => Err(HoldError::NotOurs),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(HoldError::Io(error)),
        };
        if !is_folder(&self.folder)? {
            return Ok(false);
        }
        if !owned_by_me(&self.folder).map_err(HoldError::Io)? {
            return Err(HoldError::NotOurs);
        }
        is_folder(&self.items())?;
        Ok(true)
    }

    /// Makes the holding folder and what belongs in it, where missing.
    fn make_ready(&self) -> Result<(), HoldError> {
        if !self.is_there()? {
            create_private_dir(&self.folder).map_err(HoldError::Io)?;
        }
        match fs::create_dir(self.items()) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(HoldError::Io(error)),
            _ => {}
        }
        let readme = self.folder.join("README.txt");
        if !is_there(&readme) {
            fs::write(readme, README).map_err(HoldError::Io)?;
        }
        Ok(())
    }

    /// The journal, item by item. A line that is not whole (the app or the PC stopped while
    /// writing it) is skipped: the step it announced had not begun.
    fn read(&self) -> Result<BTreeMap<u64, Record>, HoldError> {
        let text = match fs::read(self.journal_path()) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(HoldError::Io(error)),
        };
        let mut records: BTreeMap<u64, Record> = BTreeMap::new();
        for line in text.split(|&byte| byte == b'\n').filter_map(|line| serde_json::from_slice::<Line>(line).ok()) {
            let (id, state) = match line {
                Line::Intent { id, from, from_wide, is_dir, at, size, frees, verdict, reason } => {
                    let exact = from_wide.map_or_else(|| PathBuf::from(&from), |wide| OsString::from_wide(&wide).into());
                    let name = exact.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    let item = HeldItem { id, name, from, is_dir, removed_ms: at, size, frees, verdict, reason };
                    records.entry(id).or_insert(Record { item, from: exact, state: State::Intended });
                    continue;
                }
                Line::Moved { id, .. } => (id, State::Held),
                Line::Emptying { id, .. } => (id, State::Emptying),
                Line::Failed { id, .. } | Line::Restored { id, .. } | Line::Emptied { id, .. } | Line::Missing { id, .. } => {
                    (id, State::Done)
                }
            };
            if let Some(record) = records.get_mut(&id) {
                record.state = state;
            }
        }
        Ok(records)
    }

    /// Adds one line and waits until it is on the disk.
    fn append(&self, line: &Line) -> io::Result<()> {
        let mut journal = fs::OpenOptions::new().read(true).append(true).create(true).open(self.journal_path())?;
        let mut text = Vec::new();
        if journal.metadata()?.len() > 0 {
            // A torn line before this one must not swallow it.
            let mut last = [0u8];
            journal.seek(SeekFrom::End(-1))?;
            journal.read_exact(&mut last)?;
            if last != [b'\n'] {
                text.push(b'\n');
            }
        }
        serde_json::to_writer(&mut text, line)?;
        text.push(b'\n');
        journal.write_all(&text)?;
        journal.sync_data()
    }
}

/// Something is at the path, a link included. What cannot be looked at counts as there.
fn is_there(path: &Path) -> bool {
    let found = literal(path).and_then(fs::symlink_metadata);
    !matches!(found, Err(error) if error.kind() == io::ErrorKind::NotFound)
}
