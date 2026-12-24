//! Helpers for tests that touch a real temporary folder.
#![allow(dead_code)]

use memoger_core::winfs::RawEntry;
use std::collections::HashMap;
use std::path::Path;

pub fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

/// Writes a file of `bytes` bytes, creating the folders above it.
pub fn write(path: &Path, bytes: usize) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, vec![7u8; bytes]).unwrap();
}

pub fn junction(link: &Path, target: &Path) {
    let ok = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "mklink /J failed");
}

pub fn by_name(entries: Vec<RawEntry>) -> HashMap<String, RawEntry> {
    entries.into_iter().map(|e| (e.name.to_string_lossy().into_owned(), e)).collect()
}

/// Everything under `dir`, itself left out: relative path, kind, length, modified time and
/// attributes. Links are listed and not entered. Each entry is asked itself: a folder's
/// listing shows the times of what is in it a little late.
pub fn snapshot(dir: &Path) -> Vec<(std::path::PathBuf, &'static str, u64, u64, u32)> {
    use std::os::windows::fs::MetadataExt;
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(std::path::PathBuf, &'static str, u64, u64, u32)>) {
        for entry in memoger_core::winfs::read_dir_raw(dir).unwrap() {
            let path = dir.join(&entry.name);
            let kind = if entry.is_link() { "link" } else if entry.is_dir() { "dir" } else { "file" };
            let relative = path.strip_prefix(root).unwrap().to_path_buf();
            let own = std::fs::symlink_metadata(memoger_core::winfs::literal(&path).unwrap()).unwrap();
            out.push((relative, kind, own.len(), own.last_write_time(), own.file_attributes()));
            if kind == "dir" {
                walk(root, &path, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// Opens a file so that nobody else can open, move or delete it until the handle is dropped.
pub fn lock(path: &Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap()
}

/// `dir` with ten folders of 40-character names below it: longer than 260 characters.
pub fn deep(dir: &Path) -> std::path::PathBuf {
    let path = (0..10).fold(dir.to_path_buf(), |path, n| path.join(format!("{n}").repeat(40)));
    assert!(path.as_os_str().len() > 400);
    path
}
