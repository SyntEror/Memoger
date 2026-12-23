//! What crosses between the app and its interface. JSON, camelCase.

use memoger_core::category::Category;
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
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemDetail {
    pub info: NodeInfo,
    pub path: String,
    pub category_bytes: [u64; Category::COUNT],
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
    Io { message: String },
}
