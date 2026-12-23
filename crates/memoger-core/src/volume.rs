//! Drives, how full they are, and the line that proves the totals add up.

use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use windows_registry::LOCAL_MACHINE;

use crate::winfs;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    pub letter: char,
    pub label: String,
    pub total: u64,
    pub free: u64,
}

/// The drives Memoger can scan: internal disks formatted as NTFS.
pub fn fixed_ntfs_drives() -> Vec<Drive> {
    winfs::drive_letters()
        .into_iter()
        .filter_map(|letter| {
            let root = PathBuf::from(format!(r"{letter}:\"));
            if !winfs::is_fixed_drive(&root) {
                return None;
            }
            let (label, file_system) = winfs::volume_info(&root).ok()?;
            if !file_system.eq_ignore_ascii_case("NTFS") {
                return None;
            }
            let (total, free) = winfs::disk_space(&root).ok()?;
            Some(Drive { letter, label, total, free })
        })
        .collect()
}

/// `(total, free)` bytes of the volume that holds the folder `root`.
pub fn usage(root: &Path) -> io::Result<(u64, u64)> {
    winfs::disk_space(root)
}

/// `used = scanned + unaccounted`, with the folders that could not be read.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reconciliation {
    /// What Windows reports as used on the drive.
    pub used: u64,
    pub scanned: u64,
    /// Space no file scan can see (restore points, file-system bookkeeping) plus whatever is
    /// inside the unreadable folders.
    pub unaccounted: u64,
    pub unreadable: Vec<String>,
}

pub fn reconcile(used: u64, scanned: u64, unreadable: Vec<PathBuf>) -> Reconciliation {
    let mut unreadable: Vec<String> = unreadable.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    unreadable.sort();
    // Files can change between the scan and the reading of the drive's usage; never go negative.
    Reconciliation { used, scanned, unaccounted: used.saturating_sub(scanned), unreadable }
}

/// Whether a value of `NtfsDisableLastAccessUpdate` means Windows records "last opened".
/// The low bit is "disabled"; the high bits say who chose.
pub fn last_access_flag_means_recorded(value: u32) -> bool {
    value & 1 == 0
}

/// Whether this PC records when files were last opened. False if the setting cannot be read.
pub fn last_access_recorded() -> bool {
    LOCAL_MACHINE
        .open(r"SYSTEM\CurrentControlSet\Control\FileSystem")
        .and_then(|key| key.get_u32("NtfsDisableLastAccessUpdate"))
        .map(last_access_flag_means_recorded)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconciliation_adds_up_and_is_never_negative() {
        let r = reconcile(1_000, 900, vec![PathBuf::from(r"C:\System Volume Information")]);
        assert_eq!((r.used, r.scanned, r.unaccounted), (1_000, 900, 100));
        assert_eq!(r.unreadable, vec![r"C:\System Volume Information".to_string()]);
        assert_eq!(reconcile(900, 1_000, vec![]).unaccounted, 0);
    }

    #[test]
    fn last_access_flag_is_read_from_its_low_bit() {
        assert!(last_access_flag_means_recorded(0x8000_0002)); // system managed, recording on
        assert!(!last_access_flag_means_recorded(0x8000_0003));
        assert!(last_access_flag_means_recorded(0));
        assert!(!last_access_flag_means_recorded(1));
    }

    #[test]
    fn lists_this_pcs_fixed_ntfs_drives() {
        let drives = fixed_ntfs_drives();
        assert!(drives.iter().any(|d| d.total > d.free && d.free > 0));
        assert!(drives.iter().all(|d| d.letter.is_ascii_uppercase()));
    }

    #[test]
    fn usage_of_a_folder_is_its_drives_usage() {
        let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let drive = fixed_ntfs_drives().into_iter().find(|d| system.starts_with(d.letter)).unwrap();
        let (total, free) = usage(&std::env::temp_dir()).unwrap();
        assert_eq!(total, drive.total);
        assert!(free > 0 && free < total);
        assert!(usage(Path::new(r"Q:\no\such\drive")).is_err());
    }

    #[test]
    fn reading_the_last_access_setting_does_not_fail() {
        let _ = last_access_recorded();
    }
}
