//! Works out what Memoger knows about this PC before a scan: known folders, installed
//! programs and games.

pub mod games;
pub mod locations;
pub mod programs;

pub use locations::{known_zones, shared_stores};

use crate::zone::{Env, Zone};

/// Every zone for a scan. Order matters when two name the same folder: the later one wins,
/// so a Steam game that also has an uninstall entry is a game.
pub fn detect_zones(env: &Env) -> Vec<Zone> {
    let mut zones = known_zones(env);
    zones.extend(programs::program_zones(&programs::read_installed_programs(), env));
    zones.extend(games::game_zones(env));
    zones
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
}
