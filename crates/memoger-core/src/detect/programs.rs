//! Installed programs, from the registry entries behind Windows' "Installed apps" list.

use std::path::PathBuf;

use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

use super::locations::known_zones;
use crate::category::Category;
use crate::rules::RuleId;
use crate::zone::{Env, Owner, OwnerKind, Zone};

#[derive(Debug, Clone)]
pub struct InstalledProgram {
    pub name: String,
    pub publisher: Option<String>,
    pub install_location: Option<PathBuf>,
}

/// Reads every uninstall entry. Never fails: a key that cannot be read is skipped.
pub fn read_installed_programs() -> Vec<InstalledProgram> {
    const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    const UNINSTALL_32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
    let roots: [(&Key, &str); 3] =
        [(LOCAL_MACHINE, UNINSTALL), (LOCAL_MACHINE, UNINSTALL_32), (CURRENT_USER, UNINSTALL)];
    let mut programs = Vec::new();
    for (hive, path) in roots {
        let Ok(uninstall) = hive.open(path) else { continue };
        let Ok(names) = uninstall.keys() else { continue };
        for entry in names {
            let Ok(key) = uninstall.open(&entry) else { continue };
            let Ok(name) = key.get_string("DisplayName") else { continue };
            let install_location = key.get_string("InstallLocation").ok().and_then(|l| clean_location(&l));
            let publisher = key.get_string("Publisher").ok().filter(|p| !p.trim().is_empty());
            programs.push(InstalledProgram { name, publisher, install_location });
        }
    }
    programs
}

/// Registry text to a path: no quotes, no trailing separator, backslashes only.
fn clean_location(raw: &str) -> Option<PathBuf> {
    let cleaned = raw.trim().trim_matches('"').trim().replace('/', r"\");
    let cleaned = cleaned.trim_end_matches('\\');
    (!cleaned.is_empty()).then(|| {
        // "C:" alone means the drive root.
        if cleaned.ends_with(':') { PathBuf::from(format!(r"{cleaned}\")) } else { PathBuf::from(cleaned) }
    })
}

/// A program installed under a folder with one of these names is a game.
const GAME_LIBRARY_FOLDERS: [&str; 8] =
    ["Games", "XboxGames", "SteamLibrary", "Epic Games", "GOG Games", "Riot Games", "EA Games", "Rockstar Games"];

/// One zone per program that names a folder of its own: Apps, or Games when the folder is
/// inside a games library. An entry is dropped when its
/// folder is missing, relative, a drive root, a folder the known-locations table already
/// describes, or anything inside the Windows folder.
pub fn program_zones(programs: &[InstalledProgram], env: &Env) -> Vec<Zone> {
    let lower = |p: &std::path::Path| p.to_string_lossy().to_lowercase();
    let known: Vec<String> = known_zones(env).iter().map(|z| lower(&z.path)).collect();
    let windows = format!(r"{}\", lower(&env.windows));
    programs
        .iter()
        .filter_map(|program| {
            let location = program.install_location.as_ref()?;
            let key = lower(location);
            let specific = location.is_absolute()
                && location.parent().is_some()
                && !known.contains(&key)
                && !key.starts_with(&windows);
            let is_game = location
                .components()
                .any(|part| GAME_LIBRARY_FOLDERS.iter().any(|g| part.as_os_str().eq_ignore_ascii_case(g)));
            let (category, kind, rule) = if is_game {
                (Category::Games, OwnerKind::Game, RuleId::InstalledGame)
            } else {
                (Category::Apps, OwnerKind::Program, RuleId::InstalledProgram)
            };
            specific.then(|| Zone {
                tool_homes: false,
                path: location.clone(),
                category: Some(category),
                owner: Some(Owner { name: program.name.clone(), kind, confirmed: true }),
                child_owner: false,
                rule,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::category::Category;
    use crate::zone::{Owner, OwnerKind};

    #[test]
    fn only_a_specific_install_folder_becomes_a_zone() {
        let env = Env::fake(r"C:\", r"C:\Users\b");
        let p = |n: &str, l: &str| InstalledProgram { name: n.into(), publisher: None, install_location: Some(l.into()) };
        let z = program_zones(
            &[
                p("Docker Desktop", r"C:\Program Files\Docker"),
                p("Broken A", r"C:\"),
                p("Broken B", r"C:\Program Files"),
                p("Broken C", r"C:\Windows"),
                p("Broken D", r"C:\Users\b"),
                p("Broken E", r"c:\windows\System32\DriverStore"),
                p("Broken F", r"relative\folder"),
                InstalledProgram { name: "No location".into(), publisher: None, install_location: None },
            ],
            &env,
        );
        assert_eq!(z.len(), 1);
        assert_eq!(z[0].path, std::path::Path::new(r"C:\Program Files\Docker"));
        assert_eq!(z[0].category, Some(Category::Apps));
        assert_eq!(
            z[0].owner,
            Some(Owner { name: "Docker Desktop".into(), kind: OwnerKind::Program, confirmed: true })
        );
    }

    #[test]
    fn program_and_game_zones_name_their_rule() {
        let env = Env::fake(r"C:\", r"C:\Users\b");
        let p = |n: &str, l: &str| InstalledProgram { name: n.into(), publisher: None, install_location: Some(l.into()) };
        let z = program_zones(&[p("Docker Desktop", r"C:\Program Files\Docker"), p("Cyberpunk 2077", r"C:\Games\Cyberpunk 2077")], &env);
        assert_eq!(z[0].rule, RuleId::InstalledProgram);
        assert_eq!(z[1].rule, RuleId::InstalledGame);
    }

    #[test]
    fn installed_programs_carry_their_publisher() {
        assert!(read_installed_programs().iter().any(|p| p.publisher.as_deref().is_some_and(|name| !name.is_empty())));
    }

    #[test]
    fn registry_text_is_cleaned_into_a_path() {
        assert_eq!(clean_location("\"C:\\Program Files\\Foo\\\" "), Some(PathBuf::from(r"C:\Program Files\Foo")));
        assert_eq!(clean_location("C:/Games/Foo/"), Some(PathBuf::from(r"C:\Games\Foo")));
        assert_eq!(clean_location("   "), None);
    }

    #[test]
    fn reading_the_registry_never_fails() {
        // This PC has installed programs; at least one names itself.
        assert!(read_installed_programs().iter().any(|p| !p.name.is_empty()));
    }


    #[test]
    fn a_program_installed_in_a_games_folder_is_a_game() {
        let env = Env::fake(r"C:\", r"C:\Users\b");
        let p = |n: &str, l: &str| InstalledProgram { name: n.into(), publisher: None, install_location: Some(l.into()) };
        let z = program_zones(
            &[
                p("Cyberpunk 2077", r"C:\Games\Cyberpunk 2077"),
                p("Fortnite", r"D:\epic games\Fortnite"),
                p("Game Maker", r"C:\Program Files\GamesStudio\Maker"),
            ],
            &env,
        );
        assert_eq!(z[0].category, Some(Category::Games));
        assert_eq!(z[0].owner, Some(Owner { name: "Cyberpunk 2077".into(), kind: OwnerKind::Game, confirmed: true }));
        assert_eq!(z[1].category, Some(Category::Games));
        // "GamesStudio" merely contains the word; only a whole folder name counts.
        assert_eq!(z[2].category, Some(Category::Apps));
        assert_eq!(z[2].owner.as_ref().unwrap().kind, OwnerKind::Program);
    }
}
