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
