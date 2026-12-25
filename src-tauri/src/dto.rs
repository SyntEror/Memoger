//! What crosses between the app and its interface. JSON, camelCase.

use memoger_core::category::Category;
use memoger_core::explain::Explanation;
use memoger_core::holding::{HeldItem, Settled};
use memoger_core::index::{NodeInfo, Totals};
use memoger_core::volume::Reconciliation;
use serde::{Deserialize, Serialize};

/// One item of one scan. The interface never sends a path: it sends this, and the app looks
/// the path up in the scan it made itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemRef {
    pub scan: u32,
    pub node: u32,
}

/// What to scan: a drive from `list_drives`, or a folder of the current scan.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ScanRoot {
    Drive { letter: char },
    Folder { item: ItemRef },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub totals: Totals,
    /// The folder being read.
    pub current: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub scan: u32,
    pub root: String,
    /// The item the scan starts at; the list opens on its children.
    pub root_node: u32,
    pub whole_drive: bool,
    pub totals: Totals,
    /// Only for a whole drive: what Windows says is used against what the scan found.
    pub reconciliation: Option<Reconciliation>,
    /// Folders Windows would not let us list, for any scan: what is inside is not counted.
    pub unreadable: Vec<String>,
    /// Size and free space of the drive the scan is on, read when the scan finished.
    pub drive_total: u64,
    pub drive_free: u64,
    /// False when Windows is set not to update "last opened" dates, so they mean nothing.
    pub last_access_recorded: bool,
    /// Something was moved, put back or deleted for good since this scan: folder sizes and
    /// tiles are from before.
    pub stale: bool,
    /// The app runs as administrator, so removal is off.
    pub elevated: bool,
    /// When the saved scans this one can be compared with were taken, newest first.
    pub earlier: Vec<i64>,
    /// Why this scan could not be saved for a later comparison.
    pub not_saved: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemDetail {
    pub info: NodeInfo,
    pub path: String,
    pub category_bytes: [u64; Category::COUNT],
    pub explanation: Explanation,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalLine {
    pub info: NodeInfo,
    pub path: String,
    pub explanation: Explanation,
}

/// What would happen to the items on the removal list.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalReview {
    pub safe: Vec<RemovalLine>,
    /// "The app cannot vouch for these."
    pub review: Vec<RemovalLine>,
    /// Cannot be moved at all, or are inside another chosen item; `cannot_remove` says why.
    pub refused: Vec<RemovalLine>,
    /// What moving every `safe` and `review` line, and then emptying the holding area, gives back.
    pub frees: u64,
    /// The holding area they go to.
    pub holding: String,
}

/// How a search for duplicates ended. The sets themselves are a list like any other.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicatesFound {
    pub sets: usize,
    /// Files that could not be compared: in use, refused, changed or no longer on the disk.
    pub unread: usize,
    /// Files whose "last opened" date Windows may have moved.
    pub dates_may_move: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedItem {
    pub info: NodeInfo,
    pub path: String,
}

/// Which items would free a given amount. Nothing is put on the removal list by asking.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalPlan {
    /// Safe items to add.
    pub add: Vec<PlannedItem>,
    /// What the removal list frees as it is, and with `add`.
    pub listed: u64,
    pub total: u64,
    /// How far `total` stays below the goal.
    pub short: u64,
    /// Packages shared between projects: what adding all of these frees on top.
    pub shared: Option<SharedPackages>,
    /// Review items to look at when there is a shortfall. Never added by the app.
    pub review: Vec<PlannedItem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedPackages {
    pub nodes: Vec<u32>,
    pub frees: u64,
}

/// One held item. The interface sends this, never a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HeldRef {
    pub drive: char,
    pub id: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RemovalResult {
    Moved { node: u32, held: HeldRef },
    Skipped { node: u32, why: String },
    Refused { node: u32, why: String },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldEntry {
    pub at: HeldRef,
    pub item: HeldItem,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldList {
    pub items: Vec<HeldEntry>,
    pub size: u64,
    pub frees: u64,
    /// What an interrupted run had left, and how it was settled just now.
    pub settled: Vec<Settled>,
    /// Holding folders that could not be opened, each with why: what they hold is not listed.
    pub unusable: Vec<String>,
    /// The app runs as administrator: it only looks.
    pub elevated: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RestoreResult {
    Restored { at: HeldRef, path: String },
    Blocked { at: HeldRef, why: String },
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EmptyResult {
    Emptied { at: HeldRef },
    Failed { at: HeldRef, why: String },
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AppError {
    /// Nothing has been scanned yet.
    NoScan,
    /// The id belongs to an earlier scan; the interface should reload.
    StaleScan,
    ScanRunning,
    NotFound,
    NotAFolder,
    Cancelled,
    /// The app runs as administrator: it changes nothing on the drive then.
    Elevated,
    Io { message: String },
}
