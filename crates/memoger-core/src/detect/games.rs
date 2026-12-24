//! Games, from the launchers' own records: Steam's library and app manifests, Epic's
//! manifest files. These are small text files the launchers write; no game file is opened.

use std::path::{Path, PathBuf};

use windows_registry::CURRENT_USER;

use crate::category::Category;
use crate::zone::{Env, Owner, OwnerKind, Zone};

/// The `"key" "value"` pairs of a Valve text file (VDF, ACF), in order, at any depth.
fn pairs(text: &str) -> Vec<(String, String)> {
    // A quoted string is `Some`, a brace is `None`.
    let mut tokens: Vec<Option<String>> = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                let mut s = String::new();
                loop {
                    match chars.next() {
                        None | Some('"') => break,
                        // `\\` is a backslash and `\"` a quote.
                        Some('\\') => s.extend(chars.next()),
                        Some(ch) => s.push(ch),
                    }
                }
                tokens.push(Some(s));
            }
            '{' | '}' => tokens.push(None),
            _ => {}
        }
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < tokens.len() {
        // A key followed by a brace opens a section; a key followed by a string is a pair.
        if let (Some(key), Some(value)) = (&tokens[i], &tokens[i + 1]) {
            out.push((key.clone(), value.clone()));
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}

/// The library folders listed in Steam's `libraryfolders.vdf`.
pub fn parse_library_folders(vdf: &str) -> Vec<PathBuf> {
    pairs(vdf).into_iter().filter(|(k, _)| k.eq_ignore_ascii_case("path")).map(|(_, v)| v.into()).collect()
}

/// `(name, installdir)` from a Steam `appmanifest_*.acf`.
pub fn parse_app_manifest(acf: &str) -> Option<(String, String)> {
    let pairs = pairs(acf);
    let get = |key: &str| pairs.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.clone());
    Some((get("name")?, get("installdir")?))
}

/// `(DisplayName, InstallLocation)` from an Epic Games Launcher `.item` manifest.
pub fn parse_epic_item(json: &str) -> Option<(String, PathBuf)> {
    let item: serde_json::Value = serde_json::from_str(json).ok()?;
    Some((item["DisplayName"].as_str()?.to_owned(), item["InstallLocation"].as_str()?.into()))
}

fn game_zone(path: PathBuf, name: &str) -> Zone {
    Zone {
        tool_homes: false,
        path,
        category: Some(Category::Games),
        owner: Some(Owner { name: name.to_owned(), kind: OwnerKind::Game, confirmed: true }),
        child_owner: false,
        rule: crate::rules::RuleId::InstalledGame,
    }
}

/// Each Steam library's `steamapps` folder, and each installed game inside it.
fn steam_zones(steam: &Path) -> Vec<Zone> {
    let Ok(vdf) = std::fs::read_to_string(steam.join(r"steamapps\libraryfolders.vdf")) else { return Vec::new() };
    let mut libraries = parse_library_folders(&vdf);
    if !libraries.iter().any(|l| l.as_os_str().eq_ignore_ascii_case(steam.as_os_str())) {
        libraries.push(steam.to_path_buf());
    }
    let mut zones = Vec::new();
    for library in libraries {
        let apps = library.join("steamapps");
        let Ok(entries) = std::fs::read_dir(&apps) else { continue };
        zones.push(game_zone(apps.clone(), "Steam"));
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            let manifest = std::fs::read_to_string(entry.path()).ok().and_then(|acf| parse_app_manifest(&acf));
            if let Some((game, install_dir)) = manifest {
                zones.push(game_zone(apps.join("common").join(install_dir), &game));
            }
        }
    }
    zones
}

/// Each game the Epic Games Launcher has a manifest for.
fn epic_zones(manifests: &Path) -> Vec<Zone> {
    let Ok(entries) = std::fs::read_dir(manifests) else { return Vec::new() };
    entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("item")))
        .filter_map(|e| parse_epic_item(&std::fs::read_to_string(e.path()).ok()?))
        .map(|(name, location)| game_zone(location, &name))
        .collect()
}

/// Every game folder the launchers on this PC know about. Never fails.
pub fn game_zones(env: &Env) -> Vec<Zone> {
    let steam = CURRENT_USER
        .open(r"Software\Valve\Steam")
        .and_then(|key| key.get_string("SteamPath"))
        .map(|path| PathBuf::from(path.replace('/', r"\")))
        .unwrap_or_else(|_| env.system_drive.join(r"Program Files (x86)\Steam"));
    let mut zones = steam_zones(&steam);
    zones.extend(epic_zones(&env.program_data.join(r"Epic\EpicGamesLauncher\Data\Manifests")));
    zones
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::category::Category;

    #[test]
    fn parses_steam_library_folders() {
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n}";
        assert_eq!(
            parse_library_folders(vdf),
            vec![PathBuf::from(r"C:\Program Files (x86)\Steam"), PathBuf::from(r"D:\SteamLibrary")]
        );
    }

    #[test]
    fn parses_a_steam_app_manifest() {
        let acf = "\"AppState\"\n{\n\t\"appid\"\t\"730\"\n\t\"name\"\t\"Counter-Strike 2\"\n\t\"installdir\"\t\"Counter-Strike Global Offensive\"\n}";
        assert_eq!(
            parse_app_manifest(acf),
            Some(("Counter-Strike 2".into(), "Counter-Strike Global Offensive".into()))
        );
        assert_eq!(parse_app_manifest("garbage"), None);
    }

    #[test]
    fn parses_an_epic_manifest() {
        assert_eq!(
            parse_epic_item(r#"{"DisplayName":"Fortnite","InstallLocation":"C:\\Program Files\\Epic Games\\Fortnite"}"#),
            Some(("Fortnite".into(), PathBuf::from(r"C:\Program Files\Epic Games\Fortnite")))
        );
        assert_eq!(parse_epic_item("{}"), None);
        assert_eq!(parse_epic_item("not json"), None);
    }

    #[test]
    fn steam_folders_become_game_zones() {
        let t = tempfile::tempdir().unwrap();
        let steam = t.path().join("Steam");
        let lib2 = t.path().join("Lib2");
        std::fs::create_dir_all(steam.join("steamapps")).unwrap();
        std::fs::create_dir_all(lib2.join("steamapps")).unwrap();
        let escaped = |p: &std::path::Path| p.to_string_lossy().replace('\\', r"\\");
        std::fs::write(
            steam.join(r"steamapps\libraryfolders.vdf"),
            format!("\"libraryfolders\"\n{{\n\"0\"\n{{\n\"path\" \"{}\"\n}}\n\"1\"\n{{\n\"path\" \"{}\"\n}}\n}}", escaped(&steam), escaped(&lib2)),
        )
        .unwrap();
        std::fs::write(
            lib2.join(r"steamapps\appmanifest_730.acf"),
            "\"AppState\"\n{\n\"name\" \"Counter-Strike 2\"\n\"installdir\" \"CSGO\"\n}",
        )
        .unwrap();
        std::fs::write(lib2.join(r"steamapps\appmanifest_1.acf"), "garbage").unwrap();

        let z = steam_zones(&steam);
        let at = |p: std::path::PathBuf| z.iter().find(|z| z.path == p).unwrap_or_else(|| panic!("no zone {p:?}"));
        assert_eq!(at(steam.join("steamapps")).owner.as_ref().unwrap().name, "Steam");
        assert_eq!(at(lib2.join("steamapps")).category, Some(Category::Games));
        let game = at(lib2.join(r"steamapps\common\CSGO"));
        assert_eq!(game.category, Some(Category::Games));
        assert_eq!(game.owner.as_ref().unwrap().name, "Counter-Strike 2");
        assert!(game.owner.as_ref().unwrap().confirmed);
        assert_eq!(z.len(), 3);
        assert!(z.iter().all(|z| z.rule == crate::rules::RuleId::InstalledGame), "every Steam zone is an installed game");
    }

    #[test]
    fn a_pc_without_steam_or_epic_has_no_game_zones() {
        let t = tempfile::tempdir().unwrap();
        assert!(steam_zones(&t.path().join("nope")).is_empty());
        assert!(epic_zones(&t.path().join("nope")).is_empty());
    }

    #[test]
    fn epic_manifests_become_game_zones() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("a.item"), r#"{"DisplayName":"Fortnite","InstallLocation":"D:\\Epic\\Fortnite"}"#).unwrap();
        std::fs::write(t.path().join("b.item"), "broken").unwrap();
        std::fs::write(t.path().join("c.txt"), r#"{"DisplayName":"X","InstallLocation":"D:\\X"}"#).unwrap();
        let z = epic_zones(t.path());
        assert_eq!(z.len(), 1);
        assert_eq!(z[0].path, std::path::Path::new(r"D:\Epic\Fortnite"));
        assert_eq!(z[0].owner.as_ref().unwrap().name, "Fortnite");
        assert_eq!(z[0].rule, crate::rules::RuleId::InstalledGame);
    }
}
