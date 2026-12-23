//! Works out what Memoger knows about this PC before a scan: known folders, installed
//! programs and games.

pub mod locations;

pub use locations::{known_zones, shared_stores};
