//! The table of folders Memoger knows by location. Adding a location is adding a row.

use std::path::PathBuf;

use crate::category::Category;
use crate::zone::{Env, Owner, OwnerKind, Zone};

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
    /// Skipped when this PC has no OneDrive folder.
    OneDrive,
}

struct Row {
    base: Base,
    /// Below the base. Empty for the base itself. A whole segment may be `*`.
    sub: &'static str,
    category: Option<Category>,
    owner: Option<(&'static str, OwnerKind)>,
    child_owner: bool,
}

const fn row(base: Base, sub: &'static str, category: Category, owner: &'static str, kind: OwnerKind) -> Row {
    Row { base, sub, category: Some(category), owner: Some((owner, kind)), child_owner: false }
}

/// A folder of installed programs or their data: each folder inside is its own program.
const fn programs(base: Base, sub: &'static str) -> Row {
    Row { base, sub, category: Some(Category::Apps), owner: None, child_owner: true }
}

/// The user's own files: categorized by file type.
const fn yours(base: Base, sub: &'static str) -> Row {
    Row { base, sub, category: None, owner: Some(("You", OwnerKind::You)), child_owner: false }
}

use Base::*;
use Category::{Caches, Development, RecycleBin, System};
use OwnerKind::{Program, ToolCache};

/// A tool's home folder is `Program` (it also holds binaries or settings). Only the folders
/// its documentation calls a cache are `ToolCache`.
#[rustfmt::skip]
const TABLE: &[Row] = &[
    // The user profile itself: nothing is known, but it is never a project folder, and a
    // dot-folder directly inside it is a tool's own.
    Row { base: User, sub: "", category: None, owner: None, child_owner: false },

    row(Windows, "", System, "Windows", OwnerKind::Windows),
    row(Drive, "System Volume Information", System, "Windows", OwnerKind::Windows),
    row(Drive, "Recovery", System, "Windows", OwnerKind::Windows),
    row(Drive, "$WinREAgent", System, "Windows", OwnerKind::Windows),
    row(Drive, "$SysReset", System, "Windows", OwnerKind::Windows),
    row(Drive, "Windows.old", System, "Windows", OwnerKind::Windows),
    row(Drive, "$Windows.~BT", System, "Windows", OwnerKind::Windows),
    row(Drive, "$Windows.~WS", System, "Windows", OwnerKind::Windows),
    row(Drive, "$Recycle.Bin", RecycleBin, "Recycle Bin", OwnerKind::Windows),

    programs(ProgramFiles, ""),
    programs(ProgramData, ""),
    programs(Local, ""),
    programs(Roaming, ""),
    programs(User, r"AppData\LocalLow"),
    // Programs installed for this user only, and the data of Store apps: one folder each.
    programs(Local, "Programs"),
    programs(Local, "Packages"),

    // A games library kept outside any launcher, and the Xbox app's default install folder.
    // Each folder inside is one game, by name.
    Row { base: AnyDrive, sub: "Games", category: Some(Category::Games), owner: None, child_owner: true },
    Row { base: AnyDrive, sub: "XboxGames", category: Some(Category::Games), owner: None, child_owner: true },

    // https://doc.rust-lang.org/cargo/guide/cargo-home.html (bin holds installed programs; registry and git are caches)
    row(User, ".cargo", Development, "Rust (cargo)", Program),
    row(User, r".cargo\registry", Development, "Rust (cargo)", ToolCache),
    row(User, r".cargo\git", Development, "Rust (cargo)", ToolCache),
    // https://rust-lang.github.io/rustup/installation/index.html
    row(User, ".rustup", Development, "Rust toolchains", Program),
    // https://learn.microsoft.com/en-us/nuget/consume-packages/managing-the-global-packages-and-cache-folders
    row(User, r".nuget\packages", Development, "NuGet", ToolCache),
    row(Local, "NuGet", Development, "NuGet", ToolCache),
    // https://docs.gradle.org/current/userguide/directory_layout.html (the home also holds gradle.properties)
    row(User, ".gradle", Development, "Gradle", Program),
    row(User, r".gradle\caches", Development, "Gradle", ToolCache),
    row(User, r".gradle\wrapper\dists", Development, "Gradle", ToolCache),
    // https://docs.npmjs.com/cli/v11/using-npm/config#cache
    row(Local, "npm-cache", Development, "npm", ToolCache),
    // https://docs.npmjs.com/cli/v11/configuring-npm/folders (globally installed packages, not a cache)
    row(Roaming, "npm", Development, "npm global packages", Program),
    // https://pnpm.io/settings#storedir and #cachedir (the home also holds pnpm itself and global packages)
    row(Local, "pnpm", Development, "pnpm", Program),
    row(Local, r"pnpm\store", Development, "pnpm store", ToolCache),
    row(Local, "pnpm-cache", Development, "pnpm", ToolCache),
    // https://classic.yarnpkg.com/en/docs/cli/cache and https://yarnpkg.com/configuration/yarnrc#globalFolder
    row(Local, "Yarn", Development, "Yarn", Program),
    row(Local, r"Yarn\Cache", Development, "Yarn", ToolCache),
    row(Local, r"Yarn\Berry\cache", Development, "Yarn", ToolCache),
    // https://bun.sh/docs/install/cache (the folder around it is bun's own, by the dot-folder rule)
    row(User, r".bun\install\cache", Development, "Bun", ToolCache),
    // https://go.dev/ref/mod#module-cache (GOMODCACHE defaults to %USERPROFILE%\go\pkg\mod)
    row(User, r"go\pkg\mod", Development, "Go modules", ToolCache),
    // https://pip.pypa.io/en/stable/topics/caching/
    row(Local, "pip", Development, "pip", Program),
    row(Local, r"pip\Cache", Development, "pip", ToolCache),

    row(Local, "Temp", Caches, "Temporary files", OwnerKind::Windows),
    // https://learn.microsoft.com/en-us/windows/win32/wer/collecting-user-mode-dumps
    row(Local, "CrashDumps", Caches, "Crash dumps", OwnerKind::Windows),
    row(Local, r"Microsoft\Windows\WER", Caches, "Windows error reports", OwnerKind::Windows),
    row(ProgramData, r"Microsoft\Windows\WER", Caches, "Windows error reports", OwnerKind::Windows),

    // Browser caches only. The profile folder around them holds bookmarks and passwords.
    // https://chromium.googlesource.com/chromium/src/+/main/docs/user_data_dir.md
    row(Local, r"Google\Chrome\User Data\*\Cache", Caches, "Chrome", Program),
    row(Local, r"Google\Chrome\User Data\*\Code Cache", Caches, "Chrome", Program),
    row(Local, r"Google\Chrome\User Data\*\GPUCache", Caches, "Chrome", Program),
    row(Local, r"Microsoft\Edge\User Data\*\Cache", Caches, "Edge", Program),
    row(Local, r"Microsoft\Edge\User Data\*\Code Cache", Caches, "Edge", Program),
    row(Local, r"Microsoft\Edge\User Data\*\GPUCache", Caches, "Edge", Program),
    row(Local, r"BraveSoftware\Brave-Browser\User Data\*\Cache", Caches, "Brave", Program),
    row(Local, r"BraveSoftware\Brave-Browser\User Data\*\Code Cache", Caches, "Brave", Program),
    row(Local, r"BraveSoftware\Brave-Browser\User Data\*\GPUCache", Caches, "Brave", Program),
    // https://support.mozilla.org/en-US/kb/profiles-where-firefox-stores-user-data (the cache is under Local)
    row(Local, r"Mozilla\Firefox\Profiles\*\cache2", Caches, "Firefox", Program),

    yours(User, "Documents"),
    yours(User, "Downloads"),
    yours(User, "Desktop"),
    yours(User, "Pictures"),
    yours(User, "Videos"),
    yours(User, "Music"),
    yours(OneDrive, ""),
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
            OneDrive => env.one_drive.iter().collect(),
        };
        for base in bases {
            zones.push(Zone {
                path: if row.sub.is_empty() { base.clone() } else { base.join(row.sub) },
                category: row.category,
                owner: row.owner.map(|(name, kind)| Owner { name: name.into(), kind, confirmed: true }),
                child_owner: row.child_owner,
                tool_homes: matches!(row.base, User) && row.sub.is_empty(),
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
    fn one_drive_is_yours_when_present() {
        let mut env = Env::fake(r"C:\", r"C:\Users\b");
        assert!(!known_zones(&env).iter().any(|z| z.path.ends_with("OneDrive")));
        env.one_drive = Some(r"C:\Users\b\OneDrive".into());
        let z = known_zones(&env);
        assert_eq!(find(&z, r"C:\Users\b\OneDrive").owner.as_ref().unwrap().kind, OwnerKind::You);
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
