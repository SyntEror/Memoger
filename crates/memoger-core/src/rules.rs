//! The rule table: every verdict Memoger can give, the words shown for it, and the proofs a
//! Safe verdict needs. One table, so nothing is called safe from a place the table does not name.

use crate::zone::is_project_marker;
use serde::{Deserialize, Serialize};

/// What Memoger says about removing an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    /// Proof holds and it comes back.
    Safe,
    /// Nothing vouches for it: the owner decides.
    Review,
    /// Must stay. It cannot go on the removal list.
    Keep,
}

impl Verdict {
    pub const ALL: [Verdict; 3] = [Verdict::Safe, Verdict::Review, Verdict::Keep];
}

/// Which row of the table decided. Stored as one byte per item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum RuleId {
    // Review
    Default,
    YourFiles,
    CloudSynced,
    Leftover,
    Unverified,
    LinkedInto,
    HoldsUnsafe,
    Unread,
    Temp,
    Link,
    // Keep
    System,
    RecycleBin,
    HoldingArea,
    ProgramsRoot,
    InstalledProgram,
    InstalledGame,
    ProgramData,
    StoreAppData,
    ToolHome,
    BrowserProfile,
    // Safe
    NodeModules,
    CargoTarget,
    NextBuild,
    TurboCache,
    DotnetOutput,
    PyCache,
    PackageCache,
    CacheDirTag,
    TempOld,
    BrowserCache,
    CrashDumps,
}

impl RuleId {
    /// Every rule, in the order of its byte value.
    pub const ALL: [RuleId; 31] = {
        use RuleId::*;
        [
            Default, YourFiles, CloudSynced, Leftover, Unverified, LinkedInto, HoldsUnsafe, Unread, Temp, Link,
            System, RecycleBin, HoldingArea, ProgramsRoot, InstalledProgram, InstalledGame, ProgramData,
            StoreAppData, ToolHome, BrowserProfile,
            NodeModules, CargoTarget, NextBuild, TurboCache, DotnetOutput, PyCache, PackageCache,
            CacheDirTag, TempOld, BrowserCache, CrashDumps,
        ]
    };

    /// The rule a stored byte stands for. A byte no rule has is `Default`, which is Review.
    pub fn from_u8(value: u8) -> RuleId {
        Self::ALL.get(value as usize).copied().unwrap_or(RuleId::Default)
    }

    pub fn verdict(self) -> Verdict {
        rule(self).verdict
    }

    /// True when nothing at or below an item with this rule may be called Safe on proof or on
    /// a tag: everything that must be kept, and everything that syncs to the cloud.
    pub fn blocks_safe(self) -> bool {
        self.verdict() == Verdict::Keep || self == RuleId::CloudSynced
    }

    /// The Safe rules that rest on a project being there to rebuild from.
    pub fn is_build_output(self) -> bool {
        use RuleId::*;
        matches!(self, NodeModules | CargoTarget | NextBuild | TurboCache | DotnetOutput | PyCache)
    }
}

/// The Windows place that removes a kept thing properly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    InstalledApps,
    Storage,
    RecycleBin,
}

/// One row of the table.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub id: RuleId,
    pub verdict: Verdict,
    /// For maintainers: what it matches and the proof it needs.
    pub matches: &'static str,
    /// Shown to the owner. May hold `{owner}` and `{program}`.
    pub reason: &'static str,
    /// Safe only: how it comes back and what that costs. May hold `{owner}`, `{command}`, `{folder}`.
    /// A command to type stands between backticks.
    pub comes_back: &'static str,
    /// Keep only: the Windows place that removes it properly.
    pub place: Option<Place>,
}

const fn review(id: RuleId, matches: &'static str, reason: &'static str) -> Rule {
    Rule { id, verdict: Verdict::Review, matches, reason, comes_back: "", place: None }
}

const fn keep(id: RuleId, matches: &'static str, reason: &'static str, place: Option<Place>) -> Rule {
    Rule { id, verdict: Verdict::Keep, matches, reason, comes_back: "", place }
}

const fn safe(id: RuleId, matches: &'static str, reason: &'static str, comes_back: &'static str) -> Rule {
    Rule { id, verdict: Verdict::Safe, matches, reason, comes_back, place: None }
}

/// The whole table, in `RuleId` order.
pub const RULES: &[Rule] = &[
    review(
        RuleId::Default,
        "Anything no other rule decides.",
        "Nothing Memoger knows vouches for removing this. The facts are below; you decide.",
    ),
    review(
        RuleId::YourFiles,
        "Desktop, Documents, Downloads, Pictures, Videos, Music and what is in them.",
        "Your own files. Memoger cannot see inside files, so it cannot know whether something else refers to this, such as an editing project that uses this footage.",
    ),
    review(
        RuleId::CloudSynced,
        "A OneDrive folder, or a folder a sync program registered with Windows.",
        "Inside a folder that syncs to the cloud. Removing it here also removes it from the cloud and from your other devices. To free the disk and keep the file, right-click it in File Explorer and choose Free up space.",
    ),
    review(
        RuleId::Leftover,
        "A folder directly in AppData or ProgramData that no installed program's name or publisher matches.",
        "No installed program claims this. It may hold saves, licences or settings.",
    ),
    review(
        RuleId::Unverified,
        "A cache or report location whose maker's documentation Memoger could not confirm.",
        "Looks like a cache or report folder of {owner}, but Memoger has not confirmed this location in its maker's own documentation, so it does not call it safe.",
    ),
    review(
        RuleId::LinkedInto,
        "A folder that would be Safe, with a junction or symlink elsewhere on the drive pointing into it.",
        "A link somewhere else on the drive points into this, so something depends on it.",
    ),
    review(
        RuleId::HoldsUnsafe,
        "A folder that would be Safe, holding something that is not.",
        "Something inside it is not safe to remove.",
    ),
    review(
        RuleId::Unread,
        "A folder Windows refused to list, and a folder that would be Safe holding one.",
        "Windows did not let Memoger read all of this, so it cannot judge it.",
    ),
    review(
        RuleId::Temp,
        "The Temp folders, and what in them was created or changed in the last seven days, with everything that is part of it.",
        "Temporary files that were created or changed in the last seven days, or are part of something that was. A running program or a waiting installer may still need them.",
    ),
    review(
        RuleId::Link,
        "A junction or symlink.",
        "A link to another place. It takes no space, and Memoger never removes or follows links.",
    ),
    keep(
        RuleId::System,
        "The Windows folder, System Volume Information and the paging files.",
        "Part of Windows. Removing it can stop Windows from starting or updating.",
        Some(Place::Storage),
    ),
    keep(
        RuleId::RecycleBin,
        "$Recycle.Bin.",
        "The Windows Recycle Bin: things you deleted by hand. Memoger leaves it alone.",
        Some(Place::RecycleBin),
    ),
    keep(
        RuleId::HoldingArea,
        "Memoger's own holding folder at the root of a drive.",
        "Things Memoger moved here for you. Put them back, or delete them for good, from the Holding area screen.",
        None,
    ),
    keep(
        RuleId::ProgramsRoot,
        "Program Files, ProgramData, AppData\\Local, AppData\\Roaming, LocalLow and Local\\Programs themselves.",
        "Windows keeps installed programs and their data in this folder.",
        None,
    ),
    keep(
        RuleId::InstalledProgram,
        "The install folder Windows' list of installed programs names.",
        "{owner} is installed here. Removing files by hand breaks it; uninstall it instead.",
        Some(Place::InstalledApps),
    ),
    keep(
        RuleId::InstalledGame,
        "A game's folder, from a launcher's record or a games folder.",
        "{owner} is installed here. Uninstall it from its launcher or from Windows.",
        Some(Place::InstalledApps),
    ),
    keep(
        RuleId::ProgramData,
        "A folder directly in AppData or ProgramData whose name matches an installed program's name or publisher.",
        "Looks like the data of an installed program ({program}), matched by name. It can hold settings, saves and licences that program needs.",
        Some(Place::InstalledApps),
    ),
    keep(
        RuleId::StoreAppData,
        "AppData\\Local\\Packages and what is in it.",
        "Data of an app from the Microsoft Store. Windows removes it when the app is uninstalled.",
        Some(Place::InstalledApps),
    ),
    keep(
        RuleId::ToolHome,
        "A developer tool's own folder (.cargo, .rustup, .nuget and the like), outside its documented caches.",
        "{owner}'s own folder: the tool itself, what was installed with it, and its settings.",
        None,
    ),
    keep(
        RuleId::BrowserProfile,
        "A browser's User Data or Profiles folder, outside its cache folders.",
        "{owner}'s profile: bookmarks, passwords, history and extensions.",
        None,
    ),
    safe(
        RuleId::NodeModules,
        "node_modules with package.json beside it, and a lockfile or git.",
        "Installed packages of a project. Nothing in it is written by hand.",
        "{command} in {folder} brings it back. Needs internet unless the packages are still in the local store.",
    ),
    safe(
        RuleId::CargoTarget,
        "target with Cargo.toml beside it, holding .rustc_info.json or CACHEDIR.TAG.",
        "What cargo built for this project.",
        "`cargo build` rebuilds it. That takes build time, and no internet while the crates are still cached.",
    ),
    safe(
        RuleId::NextBuild,
        ".next with package.json beside it, and a lockfile or git.",
        "What Next.js built for this project. Next.js deletes and rewrites it itself.",
        "`next build` or `next dev` rebuilds it.",
    ),
    safe(
        RuleId::TurboCache,
        ".turbo with package.json or turbo.json beside it, and a lockfile or git.",
        "Turborepo's saved task results for this project.",
        "Turborepo fills it again as tasks run. Those runs are slower the first time.",
    ),
    safe(
        RuleId::DotnetOutput,
        "obj with a .csproj beside it; bin with a .csproj and obj beside it.",
        "What the .NET build produced for this project.",
        "`dotnet build`, or building in Visual Studio, recreates it.",
    ),
    safe(
        RuleId::PyCache,
        "__pycache__ holding nothing but .pyc and .pyo files.",
        "Compiled copies Python keeps of the code beside it.",
        "Python recreates it the next time the code runs.",
    ),
    safe(
        RuleId::PackageCache,
        "A package manager's download cache at the location its own documentation names.",
        "{owner}'s download cache.",
        "{owner} downloads these again the next time a project needs them. Needs internet, and the first install or build afterwards is slower.",
    ),
    safe(
        RuleId::CacheDirTag,
        "A folder holding a CACHEDIR.TAG file with the standard signature.",
        "The program that made this folder marked it as a cache (it holds a CACHEDIR.TAG file).",
        "That program recreates what it needs. Its first run afterwards may be slower.",
    ),
    safe(
        RuleId::TempOld,
        "Inside a Temp folder, with nothing in it created or changed in the last seven days.",
        "Temporary files nothing has created or changed for more than seven days.",
        "They do not come back, and nothing should need them. A file still in use refuses to move and is left where it is.",
    ),
    safe(
        RuleId::BrowserCache,
        "Cache, Code Cache and GPUCache inside a Chromium browser's profile.",
        "{owner}'s cache of pages it has already loaded.",
        "{owner} downloads pages again as you browse, a little slower the first time. Close {owner} first, or Windows will refuse the move.",
    ),
    safe(
        RuleId::CrashDumps,
        "AppData\\Local\\CrashDumps.",
        "Memory snapshots Windows saved when a program crashed.",
        "They do not come back. They are only useful to a developer looking into that crash.",
    ),
];

/// The row for a rule.
pub fn rule(id: RuleId) -> &'static Rule {
    &RULES[id as usize]
}

/// Lockfiles, most specific first: when a folder holds several, the first here is reported.
const LOCKFILES: [&str; 6] =
    ["pnpm-lock.yaml", "package-lock.json", "npm-shrinkwrap.json", "yarn.lock", "bun.lock", "bun.lockb"];

/// What a folder's listing says, from names alone. Letter case is ignored.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Markers {
    pub package_json: bool,
    /// pnpm-lock.yaml, package-lock.json, npm-shrinkwrap.json, yarn.lock, bun.lock or bun.lockb
    pub lockfile: Option<&'static str>,
    /// `.git`, as a folder or (in a worktree) a file.
    pub git: bool,
    pub cargo_toml: bool,
    pub csproj: Option<String>,
    pub turbo_json: bool,
    /// A folder named obj.
    pub obj: bool,
    /// `.rustc_info.json`, which cargo writes into its target folder.
    pub rustc_info: bool,
    /// A file named CACHEDIR.TAG.
    pub cache_tag: bool,
    /// `pyvenv.cfg`: the folder is a Python virtual environment.
    pub pyvenv_cfg: bool,
    /// Not empty, and every entry is a `*.pyc` or `*.pyo` file.
    pub only_pyc: bool,
    /// Any name `zone::is_project_marker` accepts.
    pub project_marker: bool,
}

impl Markers {
    /// Reads a listing: each entry is its name and whether it is a folder.
    pub fn from_names<'a>(entries: impl Iterator<Item = (&'a str, bool)>) -> Markers {
        let mut m = Markers::default();
        let (mut count, mut compiled) = (0usize, 0usize);
        let mut lock: Option<usize> = None;
        for (name, is_dir) in entries {
            count += 1;
            let lower = name.to_ascii_lowercase();
            m.project_marker |= is_project_marker(name);
            if lower == ".git" {
                m.git = true;
            }
            if is_dir {
                m.obj |= lower == "obj";
                continue;
            }
            match lower.as_str() {
                "package.json" => m.package_json = true,
                "cargo.toml" => m.cargo_toml = true,
                "turbo.json" => m.turbo_json = true,
                ".rustc_info.json" => m.rustc_info = true,
                "cachedir.tag" => m.cache_tag = true,
                "pyvenv.cfg" => m.pyvenv_cfg = true,
                _ => {}
            }
            if let Some(i) = LOCKFILES.iter().position(|l| *l == lower) {
                lock = Some(lock.map_or(i, |best| best.min(i)));
            }
            if lower.len() > ".csproj".len() && lower.ends_with(".csproj") && m.csproj.is_none() {
                m.csproj = Some(name.to_string());
            }
            if lower.ends_with(".pyc") || lower.ends_with(".pyo") {
                compiled += 1;
            }
        }
        m.lockfile = lock.map(|i| LOCKFILES[i]);
        m.only_pyc = count > 0 && compiled == count;
        m
    }
}

/// The Safe rule for a folder called `name`, if its proof holds. `beside` is the listing of the
/// folder that holds it, `inside` its own listing, `in_repo` whether the holder is in a git repository.
pub fn build_output(name: &str, beside: &Markers, inside: &Markers, in_repo: bool) -> Option<RuleId> {
    let versioned = beside.lockfile.is_some() || beside.git || in_repo;
    match name.to_ascii_lowercase().as_str() {
        "node_modules" if beside.package_json && versioned => Some(RuleId::NodeModules),
        "target" if beside.cargo_toml && (inside.rustc_info || inside.cache_tag) => Some(RuleId::CargoTarget),
        ".next" if beside.package_json && versioned => Some(RuleId::NextBuild),
        ".turbo" if (beside.package_json || beside.turbo_json) && versioned => Some(RuleId::TurboCache),
        "obj" if beside.csproj.is_some() => Some(RuleId::DotnetOutput),
        "bin" if beside.csproj.is_some() && beside.obj => Some(RuleId::DotnetOutput),
        "__pycache__" if inside.only_pyc => Some(RuleId::PyCache),
        _ => None,
    }
}

/// The folder names `build_output` knows. Asked first, so only those folders have their
/// listings read for proof.
pub fn may_be_build_output(name: &str) -> bool {
    const NAMES: [&str; 7] = ["node_modules", "target", ".next", ".turbo", "obj", "bin", "__pycache__"];
    NAMES.iter().any(|known| name.eq_ignore_ascii_case(known))
}

/// The command that brings `node_modules` back, from the lockfile beside it.
pub fn install_command(lockfile: Option<&str>) -> &'static str {
    match lockfile.map(str::to_ascii_lowercase).as_deref() {
        Some("pnpm-lock.yaml") => "pnpm install",
        Some("package-lock.json" | "npm-shrinkwrap.json") => "npm install",
        Some("yarn.lock") => "yarn install",
        Some("bun.lock" | "bun.lockb") => "bun install",
        _ => "your package manager's install command",
    }
}

/// True when `head` starts with the 43 bytes "Signature: 8a477f597d28d172789f06886806bc55".
pub fn is_cache_tag(head: &[u8]) -> bool {
    head.starts_with(b"Signature: 8a477f597d28d172789f06886806bc55")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Markers from names; a name ending in `/` is a folder.
    fn m(names: &[&str]) -> Markers {
        Markers::from_names(names.iter().map(|n| match n.strip_suffix('/') {
            Some(dir) => (dir, true),
            None => (*n, false),
        }))
    }

    #[test]
    fn every_rule_id_has_exactly_one_row() {
        assert_eq!(RULES.len(), 31);
        assert_eq!(RuleId::ALL.len(), 31);
        for id in RuleId::ALL {
            assert_eq!(rule(id).id, id);
            assert_eq!(RuleId::from_u8(id as u8), id);
        }
        assert_eq!(RuleId::from_u8(200), RuleId::Default);
    }

    #[test]
    fn the_table_is_complete() {
        for id in RuleId::ALL {
            let r = rule(id);
            assert!(!r.reason.is_empty(), "{id:?} has no reason");
            assert!(!r.matches.is_empty(), "{id:?} does not say what it matches");
            assert_eq!(!r.comes_back.is_empty(), r.verdict == Verdict::Safe, "{id:?} comes_back");
            assert!(r.place.is_none() || r.verdict == Verdict::Keep, "{id:?} place");
            assert_eq!(r.verdict, id.verdict(), "{id:?} verdict");
        }
    }

    #[test]
    fn keep_and_cloud_block_safe() {
        for id in RuleId::ALL {
            let expected = id.verdict() == Verdict::Keep || id == RuleId::CloudSynced;
            assert_eq!(id.blocks_safe(), expected, "{id:?}");
        }
    }

    #[test]
    fn build_output_rules_are_the_six_that_need_a_project() {
        let build: Vec<RuleId> = RuleId::ALL.into_iter().filter(|id| id.is_build_output()).collect();
        assert_eq!(
            build,
            [RuleId::NodeModules, RuleId::CargoTarget, RuleId::NextBuild, RuleId::TurboCache, RuleId::DotnetOutput, RuleId::PyCache]
        );
    }

    #[test]
    fn node_modules_needs_package_json_and_a_lockfile_or_git() {
        let none = Markers::default();
        assert_eq!(build_output("node_modules", &m(&["package.json", "pnpm-lock.yaml"]), &none, false), Some(RuleId::NodeModules));
        assert_eq!(build_output("node_modules", &m(&["package.json", ".git/"]), &none, false), Some(RuleId::NodeModules));
        assert_eq!(build_output("node_modules", &m(&["package.json"]), &none, true), Some(RuleId::NodeModules));
        assert_eq!(build_output("node_modules", &m(&["package.json"]), &none, false), None); // near miss: not versioned
        assert_eq!(build_output("node_modules", &m(&["pnpm-lock.yaml"]), &none, true), None); // near miss: no package.json
        assert_eq!(build_output("node_modules2", &m(&["package.json", "yarn.lock"]), &none, false), None);
    }

    #[test]
    fn target_needs_cargo_toml_and_cargos_own_files() {
        let cargo = m(&["Cargo.toml"]);
        assert_eq!(build_output("target", &cargo, &m(&[".rustc_info.json", "debug/"]), false), Some(RuleId::CargoTarget));
        assert_eq!(build_output("target", &cargo, &m(&["CACHEDIR.TAG"]), false), Some(RuleId::CargoTarget));
        assert_eq!(build_output("target", &cargo, &m(&["notes.txt"]), false), None);
        assert_eq!(build_output("target", &m(&["pom.xml"]), &m(&[".rustc_info.json"]), true), None);
    }

    #[test]
    fn next_needs_a_versioned_package_json() {
        let none = Markers::default();
        assert_eq!(build_output(".next", &m(&["package.json", "package-lock.json"]), &none, false), Some(RuleId::NextBuild));
        assert_eq!(build_output(".next", &m(&["package.json"]), &none, true), Some(RuleId::NextBuild));
        assert_eq!(build_output(".next", &m(&["package.json"]), &none, false), None);
        assert_eq!(build_output(".next", &m(&["yarn.lock", ".git/"]), &none, true), None);
    }

    #[test]
    fn turbo_needs_a_versioned_project() {
        let none = Markers::default();
        assert_eq!(build_output(".turbo", &m(&["turbo.json", ".git/"]), &none, false), Some(RuleId::TurboCache));
        assert_eq!(build_output(".turbo", &m(&["package.json", "bun.lock"]), &none, false), Some(RuleId::TurboCache));
        assert_eq!(build_output(".turbo", &m(&["turbo.json"]), &none, false), None);
        assert_eq!(build_output(".turbo", &m(&[".git/"]), &none, true), None);
    }

    #[test]
    fn bin_and_obj_need_a_csproj() {
        let none = Markers::default();
        assert_eq!(build_output("obj", &m(&["App.csproj"]), &none, false), Some(RuleId::DotnetOutput));
        assert_eq!(build_output("bin", &m(&["App.csproj", "obj/"]), &none, false), Some(RuleId::DotnetOutput));
        assert_eq!(build_output("bin", &m(&["App.csproj"]), &none, false), None);
        assert_eq!(build_output("bin", &m(&["package.json", "obj/"]), &none, true), None);
        assert_eq!(build_output("bin", &m(&["App.csproj", "obj"]), &none, false), None); // a file named obj is not the folder
        assert_eq!(build_output("obj", &m(&[".csproj"]), &none, false), None); // a bare extension is not a project file
    }

    #[test]
    fn pycache_holds_only_compiled_files() {
        let beside = Markers::default();
        assert_eq!(build_output("__pycache__", &beside, &m(&["a.cpython-312.pyc", "b.pyo"]), false), Some(RuleId::PyCache));
        assert_eq!(build_output("__pycache__", &beside, &m(&["a.pyc", "notes.txt"]), false), None);
        assert_eq!(build_output("__pycache__", &beside, &m(&[]), false), None);
        assert_eq!(build_output("__pycache__", &beside, &m(&["x.pyc/"]), false), None);
    }

    #[test]
    fn names_match_whatever_the_letter_case() {
        let none = Markers::default();
        assert_eq!(build_output("Node_Modules", &m(&["PACKAGE.JSON", "Yarn.Lock"]), &none, false), Some(RuleId::NodeModules));
        assert_eq!(m(&["Yarn.Lock"]).lockfile, Some("yarn.lock"));
        assert_eq!(m(&["APP.CSPROJ"]).csproj.as_deref(), Some("APP.CSPROJ"));
        assert!(m(&["cachedir.tag"]).cache_tag && m(&["PyVenv.cfg"]).pyvenv_cfg);
    }

    #[test]
    fn markers_know_folders_from_files() {
        assert!(m(&[".git/"]).git && m(&[".git"]).git); // a worktree's .git is a file
        assert!(m(&["obj/"]).obj && !m(&["obj"]).obj);
        assert!(!m(&["CACHEDIR.TAG/"]).cache_tag);
        assert!(m(&["go.mod"]).project_marker && m(&["pyproject.toml"]).project_marker && !m(&["readme.md"]).project_marker);
    }

    #[test]
    fn the_cache_tag_signature_is_exact() {
        assert!(is_cache_tag(b"Signature: 8a477f597d28d172789f06886806bc55\n# x"));
        assert!(is_cache_tag(b"Signature: 8a477f597d28d172789f06886806bc55"));
        assert!(!is_cache_tag(b"Signature: 8a477f597d28d172789f06886806bc56"));
        assert!(!is_cache_tag(b"Signature: 8a477f597d28d172789f06886806bc5"));
        assert!(!is_cache_tag(b" Signature: 8a477f597d28d172789f06886806bc55"));
        assert!(!is_cache_tag(b""));
    }

    #[test]
    fn install_command_follows_the_lockfile() {
        assert_eq!(install_command(Some("pnpm-lock.yaml")), "pnpm install");
        assert_eq!(install_command(Some("package-lock.json")), "npm install");
        assert_eq!(install_command(Some("npm-shrinkwrap.json")), "npm install");
        assert_eq!(install_command(Some("yarn.lock")), "yarn install");
        assert_eq!(install_command(Some("bun.lock")), "bun install");
        assert_eq!(install_command(Some("bun.lockb")), "bun install");
        assert_eq!(install_command(None), "your package manager's install command");
    }
}
