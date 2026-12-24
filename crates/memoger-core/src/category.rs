//! The twelve categories, and a thirteenth bucket for Memoger's own holding area. Every file is in
//! exactly one, so the tiles and the holding area add up to the scanned total.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    System,
    RecycleBin,
    Caches,
    Games,
    Apps,
    Development,
    Videos,
    Images,
    Audio,
    Documents,
    Archives,
    Other,
    /// What Memoger moved into its holding area. Never a file type, only that location.
    Holding,
}

impl Category {
    pub const COUNT: usize = 13;
    pub const ALL: [Category; 13] = [
        Category::System,
        Category::RecycleBin,
        Category::Caches,
        Category::Games,
        Category::Apps,
        Category::Development,
        Category::Videos,
        Category::Images,
        Category::Audio,
        Category::Documents,
        Category::Archives,
        Category::Other,
        Category::Holding,
    ];

    /// Position in `ALL`, and in every `[u64; Category::COUNT]` of bytes per category.
    pub fn index(self) -> usize {
        self as usize
    }
}

/// The category of a file that sits under no known location, from its extension.
/// `ts` is deliberately not a video here: on a developer's PC it is TypeScript.
pub fn file_type_category(name: &str) -> Category {
    let Some((_, ext)) = name.rsplit_once('.') else { return Category::Other };
    // Every known extension is at most four ASCII letters; lowercase it without allocating.
    let mut buf = [0u8; 4];
    let Some(ext_lower) = buf.get_mut(..ext.len()) else { return Category::Other };
    ext_lower.copy_from_slice(ext.as_bytes());
    ext_lower.make_ascii_lowercase();
    match &*ext_lower {
        b"mp4" | b"mkv" | b"mov" | b"avi" | b"wmv" | b"webm" | b"m4v" | b"flv" | b"mpg" | b"mpeg" | b"m2ts" => {
            Category::Videos
        }
        b"jpg" | b"jpeg" | b"png" | b"gif" | b"webp" | b"bmp" | b"tif" | b"tiff" | b"heic" | b"avif" | b"svg"
        | b"psd" | b"cr2" | b"nef" | b"arw" | b"dng" | b"ico" => Category::Images,
        b"mp3" | b"wav" | b"flac" | b"aac" | b"m4a" | b"ogg" | b"wma" | b"opus" | b"aiff" => Category::Audio,
        b"pdf" | b"doc" | b"docx" | b"xls" | b"xlsx" | b"ppt" | b"pptx" | b"txt" | b"md" | b"rtf" | b"odt"
        | b"ods" | b"odp" | b"csv" | b"epub" => Category::Documents,
        b"zip" | b"rar" | b"7z" | b"tar" | b"gz" | b"bz2" | b"xz" | b"tgz" | b"iso" | b"img" | b"msi" | b"msix"
        | b"cab" => Category::Archives,
        _ => Category::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_types_map_to_categories() {
        assert_eq!(file_type_category("Holiday.MP4"), Category::Videos);
        assert_eq!(file_type_category("main.ts"), Category::Other);
        assert_eq!(file_type_category("setup.msi"), Category::Archives);
        assert_eq!(file_type_category("noext"), Category::Other);
        assert_eq!(file_type_category("photo.jpeg"), Category::Images);
        assert_eq!(file_type_category("song.flac"), Category::Audio);
        assert_eq!(file_type_category("report.final.docx"), Category::Documents);
    }

    #[test]
    fn every_category_is_listed_once_in_index_order() {
        assert_eq!(Category::ALL.len(), Category::COUNT);
        for (i, c) in Category::ALL.iter().enumerate() {
            assert_eq!(c.index(), i);
        }
    }

    #[test]
    fn holding_is_a_thirteenth_bucket() {
        assert_eq!(Category::COUNT, 13);
        assert_eq!(Category::ALL.len(), 13);
        assert_eq!(Category::ALL[12], Category::Holding);
        assert_eq!(serde_json::to_string(&Category::Holding).unwrap(), "\"holding\"");
        for name in ["x.mp4", "x.zip", "x", "Memoger Holding"] {
            assert_ne!(file_type_category(name), Category::Holding, "{name}");
        }
    }

    #[test]
    fn wire_names_are_camel_case() {
        assert_eq!(serde_json::to_string(&Category::RecycleBin).unwrap(), "\"recycleBin\"");
        assert_eq!(serde_json::to_string(&Category::Videos).unwrap(), "\"videos\"");
    }
}
