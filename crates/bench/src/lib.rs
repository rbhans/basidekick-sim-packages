//! BASidekick Bench: one of the Sim's buildings with no window and no
//! network, and the seat a BAS operator has, given to an AI agent.
//!
//! - [`station`] is the seat: what can be seen and done from a front end.
//! - [`tools`] names those as the agent's tools and keeps every call made.
//! - [`mcp`] serves the tools over the Model Context Protocol.
//! - [`task`] is a job with a known answer, and the building a seed makes of it.
//! - [`score`] judges a run from what the building recorded.
//! - [`check`] proves a task can be solved, and that the shortcuts fail.
//!
//! The building's clock moves only when the agent waits, so the same calls
//! on the same building and seed give the same answers every time.

pub mod check;
pub mod mcp;
pub mod score;
pub mod station;
pub mod task;
pub mod tools;

use bask_sim::Package;
use std::path::Path;

/// A built-in building by its id, or a package file by its path. A
/// package dropped in the Sim's own folder is never picked up here: a run
/// names exactly the building it was made on.
pub fn building(which: &str) -> Result<Package, String> {
    if which.ends_with(".toml") {
        return Package::load(Path::new(which));
    }
    let all = Package::builtin();
    let ids: Vec<String> = all.iter().map(|p| p.id.clone()).collect();
    all.into_iter()
        .find(|p| p.id == which)
        .ok_or_else(|| format!("no building {which:?}: there's {}", ids.join(", ")))
}
