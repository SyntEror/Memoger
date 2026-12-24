//! Reads one directory listing straight from Windows.
//!
//! This is the only file in the crate with `unsafe`. It opens the directory once and takes
//! size on disk, dates and the file id of every entry from the listing itself, so files are
//! not opened (which also keeps OneDrive from downloading anything). The exceptions are
//! [`packed_size`], which asks Windows for the size of a file the listing reports as empty,
//! and [`link_count`], which opens a file for its attributes only. Neither reads contents.

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{CloseHandle, ERROR_NO_MORE_FILES, GetLastError, HANDLE, NO_ERROR};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY,
    FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileIdBothDirectoryInfo,
    GetCompressedFileSizeW, GetDiskFreeSpaceExW, GetDriveTypeW, GetFileInformationByHandle,
    GetFileInformationByHandleEx, GetLogicalDrives, GetVolumeInformationW, OPEN_EXISTING,
};
use windows::core::PCWSTR;

/// One entry of a directory listing, as Windows reports it.
#[derive(Debug, Clone)]
pub struct RawEntry {
    pub name: OsString,
    /// `FILE_ATTRIBUTE_*` bits.
    pub attributes: u32,
    /// 0 when the entry is not a reparse point.
    pub reparse_tag: u32,
    /// The nominal size (EndOfFile).
    pub logical_size: u64,
    /// Space on disk (AllocationSize). Zero for cloud-only files.
    pub disk_size: u64,
    /// Unix milliseconds.
    pub created_ms: i64,
    pub modified_ms: i64,
    pub accessed_ms: i64,
    /// The NTFS file id. Names that share it are hard links to one file.
    pub file_id: u64,
    /// Where a link points. Set only when `is_link()`, and only if Windows could tell us.
    pub link_target: Option<PathBuf>,
}

impl RawEntry {
    pub fn is_dir(&self) -> bool {
        self.attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0
    }

    /// A junction, symlink or mount point: another name for something that lives elsewhere.
    /// Never walk these.
    pub fn is_link(&self) -> bool {
        self.attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 && is_name_surrogate(self.reparse_tag)
    }
}

/// Microsoft's own test for "this reparse point stands in for another name".
/// OneDrive folders are reparse points too, but not name surrogates: they are real folders.
pub fn is_name_surrogate(tag: u32) -> bool {
    tag & 0x2000_0000 != 0
}

/// Lists `dir` without "." and "..". Works on paths longer than 260 characters.
pub fn read_dir_raw(dir: &Path) -> io::Result<Vec<RawEntry>> {
    let wide = verbatim(dir)?;
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
    }?;
    let handle = Owned(handle);

    // u64 elements keep the buffer aligned for FILE_ID_BOTH_DIR_INFO. 64 KiB per read.
    let mut buf = vec![0u64; 8 * 1024];
    let buf_bytes = (buf.len() * 8) as u32;
    let mut out = Vec::new();
    loop {
        // SAFETY: the buffer is valid for `buf_bytes` bytes and the handle is open.
        let read = unsafe {
            GetFileInformationByHandleEx(handle.0, FileIdBothDirectoryInfo, buf.as_mut_ptr().cast(), buf_bytes)
        };
        if let Err(e) = read {
            if e.code() == ERROR_NO_MORE_FILES.to_hresult() {
                break;
            }
            return Err(e.into());
        }
        let base = buf.as_ptr().cast::<u8>();
        let mut offset = 0usize;
        loop {
            // SAFETY: Windows filled the buffer with a chain of entries; each `NextEntryOffset`
            // stays inside it, and the name's `FileNameLength` bytes follow the fixed part.
            let (info, name) = unsafe {
                let info = &*base.add(offset).cast::<FILE_ID_BOTH_DIR_INFO>();
                let name = std::slice::from_raw_parts(
                    std::ptr::addr_of!(info.FileName).cast::<u16>(),
                    info.FileNameLength as usize / 2,
                );
                (info, name)
            };
            if name != [b'.' as u16] && name != [b'.' as u16, b'.' as u16] {
                let name = OsString::from_wide(name);
                let is_reparse = info.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0;
                // For a reparse point the listing reuses the EaSize field for the tag.
                let reparse_tag = if is_reparse { info.EaSize } else { 0 };
                let link_target = (is_reparse && is_name_surrogate(reparse_tag))
                    .then(|| std::fs::read_link(dir.join(&name)).ok().map(plain))
                    .flatten();
                let logical_size = info.EndOfFile.max(0) as u64;
                let mut disk_size = info.AllocationSize.max(0) as u64;
                if disk_size == 0 && logical_size > LARGEST_RESIDENT && info.FileAttributes & HOLDS_NO_DATA == 0 {
                    disk_size = packed_size(&dir.join(&name)).unwrap_or(0);
                }
                out.push(RawEntry {
                    attributes: info.FileAttributes,
                    reparse_tag,
                    logical_size,
                    disk_size,
                    created_ms: unix_ms(info.CreationTime),
                    modified_ms: unix_ms(info.LastWriteTime),
                    accessed_ms: unix_ms(info.LastAccessTime),
                    file_id: info.FileId as u64,
                    link_target,
                    name,
                });
            }
            if info.NextEntryOffset == 0 {
                break;
            }
            offset += info.NextEntryOffset as usize;
        }
    }
    Ok(out)
}

/// A file this small can live inside its own record in the file table and occupy no clusters.
const LARGEST_RESIDENT: u64 = 4096;

/// Folders, sparse files and cloud files that are not downloaded: zero really means zero.
/// (DIRECTORY, SPARSE_FILE, OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS.)
const HOLDS_NO_DATA: u32 = 0x10 | 0x200 | 0x1000 | 0x4_0000 | 0x40_0000;

/// The space a file takes when the listing says none. Files packed by `compact /exe`, which is
/// what CompactOS and game compressors use, keep their data where the listing does not count
/// it. Asking does not read the file's contents.
fn packed_size(file: &Path) -> Option<u64> {
    let wide = verbatim(file).ok()?;
    let mut high = 0u32;
    // SAFETY: `wide` is a NUL-terminated UTF-16 string and `high` is valid for the call.
    let low = unsafe { GetCompressedFileSizeW(PCWSTR(wide.as_ptr()), Some(&mut high)) };
    // SAFETY: reads the calling thread's last error code.
    if low == u32::MAX && unsafe { GetLastError() } != NO_ERROR {
        return None;
    }
    Some((u64::from(high) << 32) | u64::from(low))
}

/// How many names the file has on its volume. Opens the file for attributes only: nothing
/// is read, a link is not followed, and a cloud-only file is not downloaded.
pub fn link_count(file: &Path) -> io::Result<u32> {
    let wide = verbatim(file)?;
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
    }?;
    let handle = Owned(handle);
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open and `info` is valid for the call.
    unsafe { GetFileInformationByHandle(handle.0, &mut info) }?;
    Ok(info.nNumberOfLinks)
}

struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateFileW and is closed exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The `\\?\` form of the path: no 260-character limit and no name normalization, so a
/// folder named "x." or "x " is opened as it is really called.
fn verbatim(dir: &Path) -> io::Result<Vec<u16>> {
    let abs = if dir.is_absolute() { dir.to_path_buf() } else { std::path::absolute(dir)? };
    let mut wide: Vec<u16> = Vec::with_capacity(abs.as_os_str().len() + 5);
    // A path that already starts with two backslashes is verbatim or a network path: leave it.
    if !abs.as_os_str().as_encoded_bytes().starts_with(br"\\") {
        wide.extend(r"\\?\".encode_utf16());
    }
    wide.extend(abs.as_os_str().encode_wide());
    wide.push(0);
    Ok(wide)
}

/// Strips the `\\?\` or `\??\` prefix Windows puts on link targets.
fn plain(target: PathBuf) -> PathBuf {
    let wide: Vec<u16> = target.as_os_str().encode_wide().collect();
    for prefix in [r"\\?\", r"\??\"] {
        let prefix: Vec<u16> = prefix.encode_utf16().collect();
        if wide.starts_with(&prefix) {
            return OsString::from_wide(&wide[prefix.len()..]).into();
        }
    }
    target
}

/// Windows file time (100 ns ticks since 1601) to Unix milliseconds.
fn unix_ms(file_time: i64) -> i64 {
    (file_time - 116_444_736_000_000_000) / 10_000
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// The letters of every drive Windows currently has, in order.
pub fn drive_letters() -> Vec<char> {
    // SAFETY: no arguments; returns a bit per letter.
    let mask = unsafe { GetLogicalDrives() };
    ('A'..='Z').enumerate().filter(|(bit, _)| mask & (1 << bit) != 0).map(|(_, letter)| letter).collect()
}

/// True for an internal disk. False for removable, network, optical and RAM drives.
pub fn is_fixed_drive(root: &Path) -> bool {
    const DRIVE_FIXED: u32 = 3;
    let root = wide(root);
    // SAFETY: `root` is a NUL-terminated UTF-16 string that outlives the call.
    unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) == DRIVE_FIXED }
}

/// The volume's label and the name of its file system ("NTFS").
pub fn volume_info(root: &Path) -> io::Result<(String, String)> {
    let root = wide(root);
    let (mut label, mut file_system) = ([0u16; 261], [0u16; 261]);
    // SAFETY: `root` is NUL-terminated and both buffers are valid for their whole length.
    unsafe {
        GetVolumeInformationW(PCWSTR(root.as_ptr()), Some(&mut label), None, None, None, Some(&mut file_system))
    }?;
    let text = |buf: &[u16]| String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())]);
    Ok((text(&label), text(&file_system)))
}

/// `(total, free)` bytes of the volume that holds the folder `dir`.
pub fn disk_space(dir: &Path) -> io::Result<(u64, u64)> {
    let dir = wide(dir);
    let (mut total, mut free) = (0u64, 0u64);
    // SAFETY: `dir` is NUL-terminated and both out-pointers are valid for the call.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(dir.as_ptr()), None, Some(&mut total), Some(&mut free)) }?;
    Ok((total, free))
}
