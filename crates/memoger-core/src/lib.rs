//! Memoger core: scan a drive, index it, answer queries. No interface code lives here.

pub mod winfs;
pub mod category;
pub mod rules;
pub mod verdict;
pub mod zone;
pub mod detect;
#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;
pub mod index;
pub mod scan;
pub mod volume;
pub mod query;
pub mod frees;
pub mod explain;
pub mod holding;
pub mod remove;
pub mod snapshot;
pub mod leftovers;
pub mod goal;
pub mod duplicates;
