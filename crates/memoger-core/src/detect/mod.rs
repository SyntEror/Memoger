//! Works out what Memoger knows about this PC before a scan: known folders, installed
//! programs and games.

pub mod games;
pub mod locations;
pub mod programs;

pub use locations::{known_zones, shared_stores};

use std::path::PathBuf;

use windows_registry::LOCAL_MACHINE;

use crate::zone::{Classifier, Env, Zone, cloud_roots};
use programs::InstalledProgram;

/// Every zone for a scan. Order matters when two name the same folder: the later one wins,
/// so a Steam game that also has an uninstall entry is a game.
pub fn detect_zones(env: &Env) -> Vec<Zone> {
    zones_with(env, &programs::read_installed_programs())
}

fn zones_with(env: &Env, installed: &[InstalledProgram]) -> Vec<Zone> {
    // A folder a sync program registered with Windows is a cloud folder like the OneDrive ones.
    let mut env = env.clone();
    env.cloud_roots = cloud_roots(env.cloud_roots.into_iter().chain(sync_roots()).map(Some));
    let mut zones = known_zones(&env);
    zones.extend(programs::program_zones(installed, &env));
    zones.extend(games::game_zones(&env));
    zones
}

/// Folders registered with Windows as cloud sync roots. Never fails.
pub fn sync_roots() -> Vec<PathBuf> {
    const MANAGER: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager";
    let Ok(manager) = LOCAL_MACHINE.open(MANAGER) else { return Vec::new() };
    let Ok(providers) = manager.keys() else { return Vec::new() };
    let mut roots = Vec::new();
    for provider in providers {
        let Ok(users) = manager.open(format!(r"{provider}\UserSyncRoots")) else { continue };
        let Ok(values) = users.values() else { continue };
        for (_, value) in values {
            // One value per Windows account, holding that account's folder.
            let Ok(path) = String::try_from(value) else { continue };
            let path = path.trim().trim_end_matches('\\');
            if !path.is_empty() {
                roots.push(PathBuf::from(path));
            }
        }
    }
    roots
}

/// Everything a scan needs to know about this PC: every zone, and the program names that claim folders.
pub fn classifier(env: &Env) -> Classifier {
    let installed = programs::read_installed_programs();
    let claims = installed
        .iter()
        .flat_map(|p| std::iter::once(p.name.clone()).chain(p.publisher.clone()).map(|claim| (claim, p.name.clone())))
        .collect();
    Classifier::new(zones_with(env, &installed)).with_claims(claims)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_this_pc_without_failing() {
        let env = Env::from_process();
        let zones = detect_zones(&env);
        assert!(zones.len() > known_zones(&env).len(), "at least one installed program names its folder");
    }

    #[test]
    fn sync_roots_and_the_classifier_never_fail() {
        let _ = sync_roots();
        // Every Windows PC has something installed whose name or publisher starts with Microsoft.
        assert!(classifier(&Env::from_process()).claimed_by("Microsoft").is_some());
    }
}
