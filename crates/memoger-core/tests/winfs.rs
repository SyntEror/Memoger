mod common;
use common::*;
use memoger_core::winfs::{is_name_surrogate, link_count, read_dir_raw};

#[test]
fn lists_sizes_ids_and_kinds() {
    let t = tmp();
    write(&t.path().join("a.bin"), 65_536);
    std::fs::create_dir(t.path().join("sub")).unwrap();
    std::fs::hard_link(t.path().join("a.bin"), t.path().join("b.bin")).unwrap();
    junction(&t.path().join("j"), &t.path().join("sub"));
    let e = by_name(read_dir_raw(t.path()).unwrap());
    assert_eq!(e.len(), 4);
    assert_eq!(e["a.bin"].logical_size, 65_536);
    assert!(e["a.bin"].disk_size >= 65_536);
    assert_eq!(e["a.bin"].file_id, e["b.bin"].file_id);
    assert!(e["a.bin"].modified_ms > 1_600_000_000_000);
    assert!(e["sub"].is_dir() && !e["sub"].is_link());
    assert!(e["j"].is_link());
    let target = e["j"].link_target.clone().unwrap();
    assert!(target.is_absolute() && target.ends_with("sub"));
    assert!(!target.to_string_lossy().starts_with(r"\\?\"));
    assert!(!target.to_string_lossy().starts_with(r"\??\"));
}

#[test]
fn reads_directory_larger_than_one_buffer() {
    let t = tmp();
    for i in 0..5_000 {
        write(&t.path().join(format!("file-with-a-long-name-{i:05}.dat")), 0);
    }
    assert_eq!(read_dir_raw(t.path()).unwrap().len(), 5_000);
}

#[test]
fn reads_directory_beyond_260_chars() {
    let t = tmp();
    let mut deep = t.path().to_path_buf();
    for _ in 0..10 {
        deep.push("a".repeat(40));
    }
    std::fs::create_dir_all(&deep).unwrap();
    write(&deep.join("x.bin"), 1);
    assert!(deep.as_os_str().len() > 260);
    assert_eq!(read_dir_raw(&deep).unwrap().len(), 1);
}

#[test]
fn missing_directory_is_an_error() {
    assert!(read_dir_raw(&tmp().path().join("nope")).is_err());
}

#[test]
fn only_name_surrogates_are_links() {
    assert!(is_name_surrogate(0xA000_0003)); // junction
    assert!(is_name_surrogate(0xA000_000C)); // symlink
    assert!(!is_name_surrogate(0x9000_001A)); // OneDrive folder: a real directory, must be walked
}

#[test]
fn a_file_packed_by_compact_exe_counts_what_it_occupies() {
    // `compact /exe` (what CompactOS and game compressors use) keeps the data in a place the
    // directory listing reports as zero bytes.
    let t = tmp();
    let file = t.path().join("packed.bin");
    std::fs::write(&file, vec![b'a'; 4 * 1024 * 1024]).unwrap();
    let packed = std::process::Command::new("compact").args(["/c", "/exe:xpress4k"]).arg(&file).output().unwrap();
    assert!(packed.status.success(), "compact failed: {}", String::from_utf8_lossy(&packed.stdout));
    let e = by_name(read_dir_raw(t.path()).unwrap());
    assert_eq!(e["packed.bin"].logical_size, 4 * 1024 * 1024);
    let on_disk = e["packed.bin"].disk_size;
    assert!(on_disk > 0 && on_disk < 4 * 1024 * 1024, "size on disk {on_disk}");
}

#[test]
fn an_empty_sparse_file_still_counts_nothing() {
    let t = tmp();
    let file = t.path().join("sparse.bin");
    std::fs::write(&file, b"").unwrap();
    let ok = |args: &[&str]| std::process::Command::new("fsutil").args(args).arg(&file).output().unwrap().status.success();
    assert!(ok(&["sparse", "setflag"]));
    std::fs::OpenOptions::new().write(true).open(&file).unwrap().set_len(8 * 1024 * 1024).unwrap();
    let e = by_name(read_dir_raw(t.path()).unwrap());
    assert_eq!(e["sparse.bin"].logical_size, 8 * 1024 * 1024);
    assert_eq!(e["sparse.bin"].disk_size, 0);
}

#[test]
fn link_count_is_the_number_of_names_a_file_has() {
    let t = tmp();
    let file = t.path().join("a.bin");
    write(&file, 10);
    assert_eq!(link_count(&file).unwrap(), 1);
    std::fs::hard_link(&file, t.path().join("b.bin")).unwrap();
    assert_eq!(link_count(&file).unwrap(), 2);
    assert_eq!(link_count(&t.path().join("b.bin")).unwrap(), 2);
    assert!(link_count(&t.path().join("missing.bin")).is_err());
}
