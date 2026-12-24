//! Known locations ("zones") and who owns what is in them.
//!
//! A zone is a folder Memoger knows something about: its category, its owner, or both.
//! `Classifier` only answers "is this exact folder a zone?". Carrying a zone down to the
//! folders below it is the index builder's job.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::category::Category;
use crate::rules::RuleId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OwnerKind {
    Windows,
    Program,
    Game,
    Project,
    ToolCache,
    You,
    /// Memoger's own holding area.
    Memoger,
}

/// The folder at the root of a drive that holds what Memoger moved off that drive.
pub const HOLDING_DIR: &str = "Memoger Holding";

/// What an item belongs to. `confirmed` is false when the only evidence is a name match.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Owner {
    pub name: String,
    pub kind: OwnerKind,
    pub confirmed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    /// A whole segment may be `*`, which stands for any one folder name.
    pub path: PathBuf,
    /// `None`: files here are categorized by their type.
    pub category: Option<Category>,
    pub owner: Option<Owner>,
    /// Each folder directly inside is its own program, by name only (not confirmed).
    pub child_owner: bool,
    /// A folder directly inside whose name starts with a dot is a tool's own folder (`.bun`,
    /// `.vscode`): it is that tool's by name, and nothing in it is a project.
    pub tool_homes: bool,
    /// The row of the rule table that decides for this folder and what is below it.
    pub rule: RuleId,
}

/// The folders of this Windows installation and this user.
#[derive(Debug, Clone)]
pub struct Env {
    pub system_drive: PathBuf,
    pub windows: PathBuf,
    pub program_files: Vec<PathBuf>,
    pub program_data: PathBuf,
    pub user_profile: PathBuf,
    pub local_app_data: PathBuf,
    pub roaming_app_data: PathBuf,
    /// Folders that sync to the cloud: the OneDrive folders the environment names.
    pub cloud_roots: Vec<PathBuf>,
}

impl Env {
    /// Reads the real folders from the process environment, falling back to the usual layout.
    pub fn from_process() -> Env {
        let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let drive = var("SystemDrive").map_or_else(|| "C:".to_string(), |d| d.to_string_lossy().into_owned());
        let drive = format!("{}\\", drive.trim_end_matches('\\'));
        let fallback = Env::fake(&drive, &format!("{drive}Users\\Default"));
        let user_profile = var("USERPROFILE").unwrap_or(fallback.user_profile);
        let mut program_files: Vec<PathBuf> =
            ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"].iter().filter_map(|n| var(n)).collect();
        program_files.sort();
        program_files.dedup();
        Env {
            system_drive: drive.into(),
            windows: var("SystemRoot").unwrap_or(fallback.windows),
            program_files: if program_files.is_empty() { fallback.program_files } else { program_files },
            program_data: var("ProgramData").unwrap_or(fallback.program_data),
            local_app_data: var("LOCALAPPDATA").unwrap_or_else(|| user_profile.join(r"AppData\Local")),
            roaming_app_data: var("APPDATA").unwrap_or_else(|| user_profile.join(r"AppData\Roaming")),
            cloud_roots: cloud_roots(["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].map(var)),
            user_profile,
        }
    }

    /// The conventional layout on `system_drive` (written like `C:\`), for tests.
    pub fn fake(system_drive: &str, user_profile: &str) -> Env {
        let drive = PathBuf::from(system_drive);
        let user = PathBuf::from(user_profile);
        Env {
            windows: drive.join("Windows"),
            program_files: vec![drive.join("Program Files"), drive.join("Program Files (x86)")],
            program_data: drive.join("ProgramData"),
            local_app_data: user.join(r"AppData\Local"),
            roaming_app_data: user.join(r"AppData\Roaming"),
            cloud_roots: Vec::new(),
            user_profile: user,
            system_drive: drive,
        }
    }
}

/// Each folder once, whatever its letter case or trailing backslash.
pub fn cloud_roots(values: impl IntoIterator<Item = Option<PathBuf>>) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for path in values.into_iter().flatten() {
        if !roots.iter().any(|known| key(known) == key(&path)) {
            roots.push(path);
        }
    }
    roots
}

/// Lowercase letters and digits only: "Brave Software, Inc." -> "bravesoftwareinc".
pub fn squash(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Answers "is this exact folder a known zone?", ignoring letter case, and "does an installed
/// program's name claim this folder name?".
#[derive(Clone)]
pub struct Classifier {
    zones: Vec<Zone>,
    exact: HashMap<String, usize>,
    /// Zones with a `*` segment, as lowercase segments. There are only a handful.
    wildcard: Vec<(Vec<String>, usize)>,
    /// (a program's name or publisher, squashed; the name to show).
    claims: Vec<(String, String)>,
}

impl Classifier {
    /// When two zones name the same folder, the later one wins.
    pub fn new(zones: Vec<Zone>) -> Self {
        let mut exact = HashMap::new();
        let mut wildcard = Vec::new();
        for (i, zone) in zones.iter().enumerate() {
            let key = key(&zone.path);
            if key.split('\\').any(|segment| segment == "*") {
                wildcard.push((key.split('\\').map(str::to_owned).collect(), i));
            } else {
                exact.insert(key, i);
            }
        }
        Classifier { zones, exact, wildcard, claims: Vec::new() }
    }

    /// Each claim: (a program's name or publisher, the name to show).
    pub fn with_claims(mut self, claims: Vec<(String, String)>) -> Self {
        self.claims = claims.into_iter().map(|(claim, shown)| (squash(&claim), shown)).collect();
        self
    }

    /// The installed program a folder name matches: the squashed folder name has at least three
    /// characters and a squashed claim starts with it. A name match is never proof: it can make
    /// a folder Keep, and nothing Safe.
    pub fn claimed_by(&self, folder: &str) -> Option<&str> {
        let name = squash(folder);
        if name.chars().count() < 3 {
            return None;
        }
        self.claims.iter().find(|(claim, _)| claim.starts_with(&name)).map(|(_, shown)| shown.as_str())
    }

    /// The zone whose path is exactly `dir`. Folders below a zone get `None` here.
    pub fn zone_at(&self, dir: &Path) -> Option<&Zone> {
        let key = key(dir);
        if let Some(&i) = self.exact.get(&key) {
            return Some(&self.zones[i]);
        }
        if self.wildcard.is_empty() {
            return None;
        }
        let segments: Vec<&str> = key.split('\\').collect();
        self.wildcard
            .iter()
            .rev()
            .find(|(pattern, _)| {
                pattern.len() == segments.len() && pattern.iter().zip(&segments).all(|(p, s)| p == "*" || p == s)
            })
            .map(|&(_, i)| &self.zones[i])
    }
}

/// Lowercase, no trailing backslash: `C:\Users\B\` and `c:\users\b` are the same folder.
fn key(path: &Path) -> String {
    let mut key = path.to_string_lossy().to_lowercase();
    while key.ends_with('\\') {
        key.pop();
    }
    key
}

/// A file or folder whose presence makes the folder holding it a project.
pub fn is_project_marker(name: &str) -> bool {
    const MARKERS: [&str; 5] = [".git", "package.json", "Cargo.toml", "pyproject.toml", "go.mod"];
    MARKERS.iter().any(|m| name.eq_ignore_ascii_case(m))
        || name.len() > ".csproj".len() && name.to_ascii_lowercase().ends_with(".csproj")
}

/// A folder with one of these names is never a project, and no project starts below it: what
/// is inside belongs to the project above. Dependencies, version history and build output
/// often carry project files of their own (`.next\package.json`).
pub const PROJECT_SKIP_DIRS: [&str; 10] =
    ["node_modules", ".git", "target", ".next", ".nuxt", ".turbo", ".output", ".svelte-kit", ".vercel", ".venv"];

/// Files Windows keeps at the root of a drive.
pub const SYSTEM_ROOT_FILES: [&str; 4] = ["pagefile.sys", "hiberfil.sys", "swapfile.sys", "DumpStack.log.tmp"];

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn zone(path: &str, category: Option<Category>) -> Zone {
        Zone { path: path.into(), category, owner: None, child_owner: false, tool_homes: false, rule: RuleId::Default }
    }

    #[test]
    fn finds_the_zone_that_is_exactly_this_folder() {
        let c = Classifier::new(vec![
            zone(r"C:\Users\b\AppData\Local", Some(Category::Apps)),
            zone(r"C:\Users\b\AppData\Local\pnpm", Some(Category::Development)),
            zone(r"C:\Users\b\AppData\Local\Google\Chrome\User Data\*\Cache", Some(Category::Caches)),
        ]);
        assert_eq!(
            c.zone_at(Path::new(r"c:\users\B\appdata\local\PNPM")).unwrap().category,
            Some(Category::Development)
        );
        assert!(c.zone_at(Path::new(r"C:\Users\b\AppData\Local\pnpm\store")).is_none());
        assert_eq!(
            c.zone_at(Path::new(r"C:\Users\b\AppData\Local\Google\Chrome\User Data\Profile 2\Cache"))
                .unwrap()
                .category,
            Some(Category::Caches)
        );
        assert!(c.zone_at(Path::new(r"C:\Users\b\AppData\Local\Google\Chrome\User Data\Profile 2")).is_none());
    }

    #[test]
    fn a_later_zone_for_the_same_folder_wins() {
        let c = Classifier::new(vec![
            zone(r"D:\Games\Portal", Some(Category::Apps)),
            zone(r"d:\games\portal\", Some(Category::Games)),
        ]);
        assert_eq!(c.zone_at(Path::new(r"D:\Games\Portal")).unwrap().category, Some(Category::Games));
    }

    #[test]
    fn drive_root_can_be_a_zone() {
        let c = Classifier::new(vec![zone(r"C:\", Some(Category::Other))]);
        assert!(c.zone_at(Path::new(r"C:\")).is_some());
        assert!(c.zone_at(Path::new(r"C:\Users")).is_none());
    }

    #[test]
    fn recognizes_project_markers() {
        assert!(is_project_marker("package.json") && is_project_marker("App.csproj") && is_project_marker(".git"));
        assert!(is_project_marker("Cargo.toml") && is_project_marker("pyproject.toml") && is_project_marker("go.mod"));
        assert!(!is_project_marker("readme.md"));
        assert!(!is_project_marker("csproj"));
    }

    #[test]
    fn fake_env_has_the_conventional_layout() {
        let env = Env::fake(r"C:\", r"C:\Users\b");
        assert_eq!(env.windows, Path::new(r"C:\Windows"));
        assert_eq!(env.local_app_data, Path::new(r"C:\Users\b\AppData\Local"));
        assert_eq!(env.roaming_app_data, Path::new(r"C:\Users\b\AppData\Roaming"));
        assert_eq!(env.program_files.len(), 2);
        assert!(env.cloud_roots.is_empty());
    }

    #[test]
    fn folder_names_are_matched_to_installed_programs() {
        let c = Classifier::new(vec![]).with_claims(vec![
            ("Docker Desktop".into(), "Docker Desktop".into()),
            ("Google LLC".into(), "Google Chrome".into()),
            ("Brave Software Inc".into(), "Brave".into()),
        ]);
        assert_eq!(c.claimed_by("Docker"), Some("Docker Desktop"));
        assert_eq!(c.claimed_by("google"), Some("Google Chrome")); // by publisher
        assert_eq!(c.claimed_by("BraveSoftware"), Some("Brave")); // spaces do not matter
        assert_eq!(c.claimed_by("Go"), None); // too short to mean anything
        assert_eq!(c.claimed_by("Zed"), None);
        assert_eq!(c.claimed_by("Docker Desktop Installer"), None); // longer than the claim: not claimed
        assert_eq!(Classifier::new(vec![]).claimed_by("Docker"), None);
    }

    #[test]
    fn squashing_keeps_letters_and_digits_only() {
        assert_eq!(squash("Brave Software, Inc."), "bravesoftwareinc");
        assert_eq!(squash("7-Zip 24.08 (x64)"), "7zip2408x64");
        assert_eq!(squash(" - "), "");
    }

    #[test]
    fn cloud_roots_come_from_every_onedrive_variable_once() {
        let roots = cloud_roots([
            Some(PathBuf::from(r"C:\Users\b\OneDrive")),
            Some(PathBuf::from(r"c:\users\B\onedrive\")),
            Some(PathBuf::from(r"C:\Users\b\OneDrive - Work")),
            None,
        ]);
        assert_eq!(roots, vec![PathBuf::from(r"C:\Users\b\OneDrive"), PathBuf::from(r"C:\Users\b\OneDrive - Work")]);
        assert!(cloud_roots([None, None, None]).is_empty());
    }

    #[test]
    fn a_classifier_can_be_copied() {
        let c = Classifier::new(vec![zone(r"C:\Games", Some(Category::Games))]).with_claims(vec![("Docker".into(), "Docker".into())]);
        let copy = c.clone();
        assert!(copy.zone_at(Path::new(r"c:\games")).is_some());
        assert_eq!(copy.claimed_by("Docker"), Some("Docker"));
    }
}
