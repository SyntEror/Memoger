//! The table of folders Memoger knows by location. Adding a location is adding a row.

use std::path::PathBuf;

use crate::category::Category;
use crate::rules::RuleId as R;
use crate::zone::{Env, HOLDING_DIR, Owner, OwnerKind, Zone};

/// Where a row's path starts.
#[derive(Clone, Copy)]
enum Base {
    /// The root of any drive, not only the system drive.
    AnyDrive,
    Drive,
    Windows,
    /// Every Program Files folder.
    ProgramFiles,
    ProgramData,
    User,
    Local,
    Roaming,
    /// Every folder that syncs to the cloud. None on a PC without one.
    Cloud,
}

struct Row {
    base: Base,
    /// Below the base. Empty for the base itself. A whole segment may be `*`.
    sub: &'static str,
    category: Option<Category>,
    owner: Option<(&'static str, OwnerKind)>,
    child_owner: bool,
    /// The row of the rule table that decides for this folder and what is below it.
    rule: R,
    /// The page of the maker's own documentation the location was confirmed on. A row whose
    /// rule is Safe must have one: a test refuses the table otherwise. Nothing else reads it.
    #[cfg_attr(not(test), allow(dead_code))]
    docs: &'static str,
}

impl Row {
    const fn docs(self, docs: &'static str) -> Row {
        Row { docs, ..self }
    }
}

const fn row(base: Base, sub: &'static str, category: Category, owner: &'static str, kind: OwnerKind, rule: R) -> Row {
    Row { base, sub, category: Some(category), owner: Some((owner, kind)), child_owner: false, rule, docs: "" }
}

/// A folder of installed programs or their data: each folder inside is its own program.
const fn programs(base: Base, sub: &'static str, rule: R) -> Row {
    Row { base, sub, category: Some(Category::Apps), owner: None, child_owner: true, rule, docs: "" }
}

/// The user's own files: categorized by file type.
const fn yours(base: Base, sub: &'static str, rule: R) -> Row {
    Row { base, sub, category: None, owner: Some(("You", OwnerKind::You)), child_owner: false, rule, docs: "" }
}

/// A browser's profile folder, and one of the three cache folders inside each profile.
const fn browser(sub: &'static str, owner: &'static str) -> Row {
    row(Local, sub, Category::Apps, owner, Program, R::BrowserProfile)
}

const fn browser_cache(sub: &'static str, owner: &'static str) -> Row {
    row(Local, sub, Caches, owner, Program, R::BrowserCache).docs(CHROMIUM)
}

use Base::*;
use Category::{Caches, Development, Games, RecycleBin, System};
use OwnerKind::{Program, ToolCache};

const CARGO: &str = "https://doc.rust-lang.org/cargo/guide/cargo-home.html";
const NUGET: &str = "https://learn.microsoft.com/en-us/nuget/consume-packages/managing-the-global-packages-and-cache-folders";
const GRADLE: &str = "https://docs.gradle.org/current/userguide/directory_layout.html";
const PNPM: &str = "https://pnpm.io/cli/store";
/// Chromium's own page states the layout for Chrome. Edge and Brave are the same engine with
/// the same three folders; that is the one Safe here resting on "same engine".
const CHROMIUM: &str = "https://chromium.googlesource.com/chromium/src/+/main/docs/user_data_dir.md";

/// A tool's home folder is `Program` and Keep (it also holds binaries or settings). Only the
/// folders its documentation calls a cache are `ToolCache` and Safe. A cache whose location the
/// maker's documentation does not state is `Unverified`: Review, never Safe.
#[rustfmt::skip]
const TABLE: &[Row] = &[
    // The user profile itself: nothing is known, but it is never a project folder, and a
    // dot-folder directly inside it is a tool's own.
    Row { base: User, sub: "", category: None, owner: None, child_owner: false, rule: R::Default, docs: "" },

    row(Windows, "", System, "Windows", OwnerKind::Windows, R::System),
    row(Drive, "System Volume Information", System, "Windows", OwnerKind::Windows, R::System),
    row(Drive, "Recovery", System, "Windows", OwnerKind::Windows, R::System),
    row(Drive, "$WinREAgent", System, "Windows", OwnerKind::Windows, R::System),
    row(Drive, "$SysReset", System, "Windows", OwnerKind::Windows, R::System),
    row(Drive, "Windows.old", System, "Windows", OwnerKind::Windows, R::System),
    row(Drive, "$Windows.~BT", System, "Windows", OwnerKind::Windows, R::System),
    row(Drive, "$Windows.~WS", System, "Windows", OwnerKind::Windows, R::System),
    row(Drive, "$Recycle.Bin", RecycleBin, "Recycle Bin", OwnerKind::Windows, R::RecycleBin),

    // What Memoger moved off a drive waits at that drive's root.
    row(AnyDrive, HOLDING_DIR, Category::Holding, "Memoger", OwnerKind::Memoger, R::HoldingArea),

    programs(ProgramFiles, "", R::ProgramsRoot),
    programs(ProgramData, "", R::ProgramsRoot),
    programs(Local, "", R::ProgramsRoot),
    programs(Roaming, "", R::ProgramsRoot),
    programs(User, r"AppData\LocalLow", R::ProgramsRoot),
    // Programs installed for this user only, and the data of Store apps: one folder each.
    programs(Local, "Programs", R::ProgramsRoot),
    programs(Local, "Packages", R::StoreAppData),

    // A games library kept outside any launcher, and the Xbox app's default install folder.
    // Each folder inside is one game, by name.
    Row { base: AnyDrive, sub: "Games", category: Some(Games), owner: None, child_owner: true, rule: R::Default, docs: "" },
    Row { base: AnyDrive, sub: "XboxGames", category: Some(Games), owner: None, child_owner: true, rule: R::Default, docs: "" },

    // bin holds installed programs; "you can always remove any part of the cache" (registry, git)
    row(User, ".cargo", Development, "Rust (cargo)", Program, R::ToolHome),
    row(User, r".cargo\registry", Development, "Rust (cargo)", ToolCache, R::PackageCache).docs(CARGO),
    row(User, r".cargo\git", Development, "Rust (cargo)", ToolCache, R::PackageCache).docs(CARGO),
    // https://rust-lang.github.io/rustup/installation/index.html
    row(User, ".rustup", Development, "Rust toolchains", Program, R::ToolHome),
    // The three folders NuGet's page names. The rest of %LOCALAPPDATA%\NuGet is not a cache.
    row(User, r".nuget\packages", Development, "NuGet", ToolCache, R::PackageCache).docs(NUGET),
    row(Local, r"NuGet\v3-cache", Development, "NuGet", ToolCache, R::PackageCache).docs(NUGET),
    row(Local, r"NuGet\plugins-cache", Development, "NuGet", ToolCache, R::PackageCache).docs(NUGET),
    // the home also holds gradle.properties
    row(User, ".gradle", Development, "Gradle", Program, R::ToolHome),
    row(User, r".gradle\caches", Development, "Gradle", ToolCache, R::PackageCache).docs(GRADLE),
    row(User, r".gradle\wrapper\dists", Development, "Gradle", ToolCache, R::PackageCache).docs(GRADLE),
    // the cache is "self-healing"
    row(Local, "npm-cache", Development, "npm", ToolCache, R::PackageCache).docs("https://docs.npmjs.com/cli/v11/commands/npm-cache"),
    // https://docs.npmjs.com/cli/v11/configuring-npm/folders (globally installed packages, not a cache)
    row(Roaming, "npm", Development, "npm global packages", Program, R::ToolHome),
    // the home also holds pnpm itself and global packages; "pnpm will download them again"
    row(Local, "pnpm", Development, "pnpm", Program, R::ToolHome),
    row(Local, r"pnpm\store", Development, "pnpm store", ToolCache, R::PackageCache).docs(PNPM),
    row(Local, "pnpm-cache", Development, "pnpm", ToolCache, R::PackageCache).docs(PNPM),
    // Yarn's pages do not state these Windows paths, so its caches are not called safe.
    row(Local, "Yarn", Development, "Yarn", Program, R::ToolHome),
    row(Local, r"Yarn\Cache", Development, "Yarn", ToolCache, R::Unverified),
    row(Local, r"Yarn\Berry\cache", Development, "Yarn", ToolCache, R::Unverified),
    // the folder around it is bun's own, by the dot-folder rule
    row(User, r".bun\install\cache", Development, "Bun", ToolCache, R::PackageCache).docs("https://bun.sh/docs/install/cache"),
    // GOMODCACHE defaults to %USERPROFILE%\go\pkg\mod; removed with `go clean -modcache`
    row(User, r"go\pkg\mod", Development, "Go modules", ToolCache, R::PackageCache).docs("https://go.dev/ref/mod#module-cache"),
    row(Local, "pip", Development, "pip", Program, R::ToolHome),
    row(Local, r"pip\Cache", Development, "pip", ToolCache, R::PackageCache).docs("https://pip.pypa.io/en/stable/topics/caching/"),

    row(Local, "Temp", Caches, "Temporary files", OwnerKind::Windows, R::Temp),
    row(Local, "CrashDumps", Caches, "Crash dumps", OwnerKind::Windows, R::CrashDumps)
        .docs("https://learn.microsoft.com/en-us/windows/win32/wer/collecting-user-mode-dumps"),
    // Microsoft's pages name only the crash-dump folder, so the report stores are not called safe.
    row(Local, r"Microsoft\Windows\WER", Caches, "Windows error reports", OwnerKind::Windows, R::Unverified),
    row(ProgramData, r"Microsoft\Windows\WER", Caches, "Windows error reports", OwnerKind::Windows, R::Unverified),

    // A browser's profile holds bookmarks and passwords: Keep. Only the cache folders inside
    // each profile are caches.
    browser(r"Google\Chrome\User Data", "Chrome"),
    browser_cache(r"Google\Chrome\User Data\*\Cache", "Chrome"),
    browser_cache(r"Google\Chrome\User Data\*\Code Cache", "Chrome"),
    browser_cache(r"Google\Chrome\User Data\*\GPUCache", "Chrome"),
    browser(r"Microsoft\Edge\User Data", "Edge"),
    browser_cache(r"Microsoft\Edge\User Data\*\Cache", "Edge"),
    browser_cache(r"Microsoft\Edge\User Data\*\Code Cache", "Edge"),
    browser_cache(r"Microsoft\Edge\User Data\*\GPUCache", "Edge"),
    browser(r"BraveSoftware\Brave-Browser\User Data", "Brave"),
    browser_cache(r"BraveSoftware\Brave-Browser\User Data\*\Cache", "Brave"),
    browser_cache(r"BraveSoftware\Brave-Browser\User Data\*\Code Cache", "Brave"),
    browser_cache(r"BraveSoftware\Brave-Browser\User Data\*\GPUCache", "Brave"),
    // Firefox keeps the profile under Roaming and its cache under Local. Mozilla's page on the
    // cache location could not be read, so the cache is not called safe.
    row(Roaming, r"Mozilla\Firefox\Profiles", Category::Apps, "Firefox", Program, R::BrowserProfile),
    browser(r"Mozilla\Firefox\Profiles", "Firefox"),
    row(Local, r"Mozilla\Firefox\Profiles\*\cache2", Caches, "Firefox", Program, R::Unverified),

    yours(User, "Documents", R::YourFiles),
    yours(User, "Downloads", R::YourFiles),
    yours(User, "Desktop", R::YourFiles),
    yours(User, "Pictures", R::YourFiles),
    yours(User, "Videos", R::YourFiles),
    yours(User, "Music", R::YourFiles),
    // Windows often moves Documents and Pictures into OneDrive; this row covers them then.
    yours(Cloud, "", R::CloudSynced),
];

/// Every known location on this PC.
pub fn known_zones(env: &Env) -> Vec<Zone> {
    let mut zones = Vec::with_capacity(TABLE.len() + 1);
    let any_drive = PathBuf::from("*");
    for row in TABLE {
        let bases: Vec<&PathBuf> = match row.base {
            AnyDrive => vec![&any_drive],
            Drive => vec![&env.system_drive],
            Windows => vec![&env.windows],
            ProgramFiles => env.program_files.iter().collect(),
            ProgramData => vec![&env.program_data],
            User => vec![&env.user_profile],
            Local => vec![&env.local_app_data],
            Roaming => vec![&env.roaming_app_data],
            Cloud => env.cloud_roots.iter().collect(),
        };
        for base in bases {
            zones.push(Zone {
                path: if row.sub.is_empty() { base.clone() } else { base.join(row.sub) },
                category: row.category,
                owner: row.owner.map(|(name, kind)| Owner { name: name.into(), kind, confirmed: true }),
                child_owner: row.child_owner,
                tool_homes: matches!(row.base, User) && row.sub.is_empty(),
                rule: row.rule,
            });
        }
    }
    zones
}

/// Stores that hard-link their files into projects. A shared file's bytes are counted here.
pub fn shared_stores(env: &Env) -> Vec<PathBuf> {
    vec![env.local_app_data.join(r"pnpm\store")]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{RuleId, Verdict, rule};
    use std::path::Path;

    fn find<'a>(zones: &'a [Zone], path: &str) -> &'a Zone {
        zones.iter().find(|z| z.path == Path::new(path)).unwrap_or_else(|| panic!("no zone for {path}"))
    }

    #[test]
    fn tool_folders_in_the_profile_are_known() {
        let env = Env::fake(r"C:\", r"C:\Users\b");
        let z = known_zones(&env);
        assert!(find(&z, r"C:\Users\b").tool_homes, "dot-folders in the profile are tool homes");
        assert!(!find(&z, r"C:\Users\b\Downloads").tool_homes);
        for cache in [r"C:\Users\b\.bun\install\cache", r"C:\Users\b\go\pkg\mod"] {
            let zone = find(&z, cache);
            assert_eq!(zone.category, Some(Category::Development), "{cache}");
            assert_eq!(zone.owner.as_ref().unwrap().kind, OwnerKind::ToolCache, "{cache}");
        }
    }

    #[test]
    fn table_covers_system_caches_toolchains_and_your_folders() {
        let env = Env::fake(r"C:\", r"C:\Users\b");
        let z = known_zones(&env);
        assert_eq!(find(&z, r"C:\Windows").category, Some(Category::System));
        assert_eq!(find(&z, r"C:\$Recycle.Bin").category, Some(Category::RecycleBin));
        assert_eq!(find(&z, r"C:\Users\b\AppData\Local\Temp").owner.as_ref().unwrap().name, "Temporary files");
        assert_eq!(find(&z, r"C:\Users\b\AppData\Local\pnpm").category, Some(Category::Development));
        assert_eq!(find(&z, r"C:\Users\b\.cargo").owner.as_ref().unwrap().name, "Rust (cargo)");
        assert_eq!(find(&z, r"C:\Users\b\Downloads").category, None);
        assert_eq!(find(&z, r"C:\Users\b\Downloads").owner.as_ref().unwrap().kind, OwnerKind::You);
        assert!(find(&z, r"C:\Users\b\AppData\Local").child_owner);
        assert!(find(&z, r"C:\Program Files (x86)").child_owner);
        assert_eq!(
            find(&z, r"C:\Users\b\AppData\Local\Mozilla\Firefox\Profiles\*\cache2").category,
            Some(Category::Caches)
        );
        // the browser profile around a cache is never a cache
        assert!(!z.iter().any(|z| z.category == Some(Category::Caches)
            && z.path == Path::new(r"C:\Users\b\AppData\Local\Google\Chrome\User Data")));
        assert_eq!(shared_stores(&env), vec![PathBuf::from(r"C:\Users\b\AppData\Local\pnpm\store")]);
    }

    #[test]
    fn every_owner_in_the_table_is_confirmed() {
        let z = known_zones(&Env::fake(r"C:\", r"C:\Users\b"));
        assert!(z.iter().filter_map(|z| z.owner.as_ref()).all(|o| o.confirmed));
    }

    #[test]
    fn a_tool_home_is_not_a_cache_but_its_cache_folder_is() {
        let z = known_zones(&Env::fake(r"C:\", r"C:\Users\b"));
        let kind = |p: &str| find(&z, p).owner.as_ref().unwrap().kind;
        // .cargo also holds installed binaries, .gradle holds gradle.properties
        assert_eq!(kind(r"C:\Users\b\.cargo"), OwnerKind::Program);
        assert_eq!(kind(r"C:\Users\b\.cargo\registry"), OwnerKind::ToolCache);
        assert_eq!(kind(r"C:\Users\b\.gradle"), OwnerKind::Program);
        assert_eq!(kind(r"C:\Users\b\.gradle\caches"), OwnerKind::ToolCache);
        assert_eq!(kind(r"C:\Users\b\AppData\Local\pnpm"), OwnerKind::Program);
        assert_eq!(kind(r"C:\Users\b\AppData\Local\pnpm\store"), OwnerKind::ToolCache);
        assert_eq!(kind(r"C:\Users\b\AppData\Roaming\npm"), OwnerKind::Program);
        assert_eq!(kind(r"C:\Users\b\AppData\Local\npm-cache"), OwnerKind::ToolCache);
    }

    #[test]
    fn the_profile_itself_is_a_zone_with_no_category_or_owner() {
        // So a stray package.json in the profile cannot make the whole profile one project.
        let z = known_zones(&Env::fake(r"C:\", r"C:\Users\b"));
        let profile = find(&z, r"C:\Users\b");
        assert!(profile.category.is_none() && profile.owner.is_none() && !profile.child_owner);
    }

    #[test]
    fn cloud_folders_are_never_your_ordinary_files() {
        let mut env = Env::fake(r"C:\", r"C:\Users\b");
        assert!(!known_zones(&env).iter().any(|z| z.rule == RuleId::CloudSynced));
        env.cloud_roots = vec![r"C:\Users\b\OneDrive".into(), r"D:\Sync".into()];
        let z = known_zones(&env);
        for root in [r"C:\Users\b\OneDrive", r"D:\Sync"] {
            let zone = find(&z, root);
            assert_eq!(zone.rule, RuleId::CloudSynced, "{root}");
            assert_eq!(zone.owner.as_ref().unwrap().kind, OwnerKind::You);
            assert_eq!(zone.category, None);
        }
    }

    #[test]
    fn every_location_names_its_rule() {
        let mut env = Env::fake(r"C:\", r"C:\Users\b");
        env.cloud_roots = vec![r"C:\Users\b\OneDrive".into()];
        let z = known_zones(&env);
        let user = |sub: &str| format!(r"C:\Users\b\{sub}");
        let local = |sub: &str| format!(r"C:\Users\b\AppData\Local\{sub}");
        let mut expected: Vec<(String, RuleId)> = vec![
            (r"C:\Users\b".into(), RuleId::Default),
            (r"*\Games".into(), RuleId::Default),
            (r"*\XboxGames".into(), RuleId::Default),
            (r"C:\$Recycle.Bin".into(), RuleId::RecycleBin),
            (r"*\Memoger Holding".into(), RuleId::HoldingArea),
            (local("Packages"), RuleId::StoreAppData),
            (local("Temp"), RuleId::Temp),
            (local("CrashDumps"), RuleId::CrashDumps),
            (r"C:\Users\b\OneDrive".into(), RuleId::CloudSynced),
        ];
        let mut all = |rule: RuleId, paths: Vec<String>| expected.extend(paths.into_iter().map(|p| (p, rule)));
        all(
            RuleId::System,
            [r"Windows", "System Volume Information", "Recovery", "$WinREAgent", "$SysReset", "Windows.old", "$Windows.~BT", "$Windows.~WS"]
                .map(|n| format!(r"C:\{n}"))
                .to_vec(),
        );
        all(
            RuleId::ProgramsRoot,
            vec![
                r"C:\Program Files".into(),
                r"C:\Program Files (x86)".into(),
                r"C:\ProgramData".into(),
                r"C:\Users\b\AppData\Local".into(),
                r"C:\Users\b\AppData\Roaming".into(),
                user(r"AppData\LocalLow"),
                local("Programs"),
            ],
        );
        all(
            RuleId::ToolHome,
            vec![user(".cargo"), user(".rustup"), user(".gradle"), user(r"AppData\Roaming\npm"), local("pnpm"), local("pip"), local("Yarn")],
        );
        all(
            RuleId::PackageCache,
            vec![
                user(r".cargo\registry"),
                user(r".cargo\git"),
                user(r".nuget\packages"),
                local(r"NuGet\v3-cache"),
                local(r"NuGet\plugins-cache"),
                user(r".gradle\caches"),
                user(r".gradle\wrapper\dists"),
                local("npm-cache"),
                local(r"pnpm\store"),
                local("pnpm-cache"),
                user(r".bun\install\cache"),
                user(r"go\pkg\mod"),
                local(r"pip\Cache"),
            ],
        );
        all(
            RuleId::Unverified,
            vec![
                local(r"Yarn\Cache"),
                local(r"Yarn\Berry\cache"),
                local(r"Microsoft\Windows\WER"),
                r"C:\ProgramData\Microsoft\Windows\WER".into(),
                local(r"Mozilla\Firefox\Profiles\*\cache2"),
            ],
        );
        for browser in [r"Google\Chrome", r"Microsoft\Edge", r"BraveSoftware\Brave-Browser"] {
            all(RuleId::BrowserProfile, vec![local(&format!(r"{browser}\User Data"))]);
            all(
                RuleId::BrowserCache,
                ["Cache", "Code Cache", "GPUCache"].map(|c| local(&format!(r"{browser}\User Data\*\{c}"))).to_vec(),
            );
        }
        all(RuleId::BrowserProfile, vec![user(r"AppData\Roaming\Mozilla\Firefox\Profiles"), local(r"Mozilla\Firefox\Profiles")]);
        all(RuleId::YourFiles, ["Documents", "Downloads", "Desktop", "Pictures", "Videos", "Music"].map(user).to_vec());

        for (path, rule) in &expected {
            assert_eq!(find(&z, path).rule, *rule, "{path}");
        }
        assert_eq!(z.len(), expected.len(), "a row of the table has no assertion here");
    }

    #[test]
    fn every_safe_location_cites_its_documentation() {
        let mut safe = 0;
        for row in TABLE {
            if rule(row.rule).verdict == Verdict::Safe {
                safe += 1;
                assert!(row.docs.starts_with("https://"), "{} is Safe without a documentation link", row.sub);
            }
        }
        assert!(safe >= 23, "the caches, the crash dumps and the browser caches are Safe rows");
    }

    #[test]
    fn the_profile_around_a_browser_cache_is_keep() {
        let z = known_zones(&Env::fake(r"C:\", r"C:\Users\b"));
        let profile = find(&z, r"C:\Users\b\AppData\Local\Google\Chrome\User Data");
        assert_eq!(profile.rule, RuleId::BrowserProfile);
        assert_eq!(rule(profile.rule).verdict, Verdict::Keep);
        assert_eq!(profile.category, Some(Category::Apps));
        assert_eq!(profile.owner, Some(Owner { name: "Chrome".into(), kind: OwnerKind::Program, confirmed: true }));
        assert!(!profile.child_owner);
    }

    #[test]
    fn caches_not_confirmed_in_documentation_are_not_safe() {
        let z = known_zones(&Env::fake(r"C:\", r"C:\Users\b"));
        for path in [
            r"C:\Users\b\AppData\Local\Yarn\Cache",
            r"C:\Users\b\AppData\Local\Yarn\Berry\cache",
            r"C:\Users\b\AppData\Local\Mozilla\Firefox\Profiles\*\cache2",
            r"C:\Users\b\AppData\Local\Microsoft\Windows\WER",
            r"C:\ProgramData\Microsoft\Windows\WER",
        ] {
            assert_eq!(find(&z, path).rule, RuleId::Unverified, "{path}");
            assert_eq!(rule(find(&z, path).rule).verdict, Verdict::Review, "{path}");
        }
    }

    #[test]
    fn nuget_is_narrowed_to_the_folders_its_documentation_names() {
        let z = known_zones(&Env::fake(r"C:\", r"C:\Users\b"));
        assert_eq!(find(&z, r"C:\Users\b\AppData\Local\NuGet\v3-cache").rule, RuleId::PackageCache);
        assert_eq!(find(&z, r"C:\Users\b\AppData\Local\NuGet\plugins-cache").rule, RuleId::PackageCache);
        assert!(!z.iter().any(|z| z.path == Path::new(r"C:\Users\b\AppData\Local\NuGet")));
    }

    #[test]
    fn the_holding_area_is_known_on_any_drive() {
        let c = crate::zone::Classifier::new(known_zones(&Env::fake(r"C:\", r"C:\Users\b")));
        for path in [r"C:\Memoger Holding", r"D:\memoger holding"] {
            let z = c.zone_at(Path::new(path)).unwrap_or_else(|| panic!("{path} is not a zone"));
            assert_eq!(z.rule, RuleId::HoldingArea);
            assert_eq!(z.category, Some(Category::Holding));
            assert_eq!(z.owner, Some(Owner { name: "Memoger".into(), kind: OwnerKind::Memoger, confirmed: true }));
        }
        assert!(c.zone_at(Path::new(r"C:\Users\b\Memoger Holding")).is_none(), "only at the root of a drive");
        assert_eq!(crate::zone::HOLDING_DIR, "Memoger Holding");
    }

    #[test]
    fn a_games_folder_at_any_drive_root_is_a_games_library() {
        let c = crate::zone::Classifier::new(known_zones(&Env::fake(r"C:\", r"C:\Users\b")));
        for path in [r"C:\Games", r"D:\games", r"E:\XboxGames"] {
            let z = c.zone_at(Path::new(path)).unwrap_or_else(|| panic!("{path} is not a zone"));
            assert_eq!(z.category, Some(Category::Games));
            assert!(z.child_owner, "each folder inside is one game");
        }
        assert!(c.zone_at(Path::new(r"C:\Users\b\Games")).is_none());
    }

    #[test]
    fn per_user_program_and_package_folders_name_their_own_programs() {
        let z = known_zones(&Env::fake(r"C:\", r"C:\Users\b"));
        assert!(find(&z, r"C:\Users\b\AppData\Local\Programs").child_owner);
        assert!(find(&z, r"C:\Users\b\AppData\Local\Packages").child_owner);
    }
}
