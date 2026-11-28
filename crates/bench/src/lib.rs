//! BASidekick Bench: one of the Sim's buildings with no window and no
//! network, and the seat a BAS operator has, given to an AI agent.
//!
//! - [`station`] is the seat: what can be seen and done from a front end.
//! - [`names`] is what the points are called from it: tidy, or as a
//!   building's installers left them.
//! - [`tools`] names those as the agent's tools and keeps every call made.
//! - [`mcp`] serves the tools over the Model Context Protocol.
//! - [`model`] puts a model in the seat with no client at all: one
//!   [`ollama`] serves on this computer, or one a hosted service does ([`api`]).
//! - [`task`] is a job with a known answer, and the building a seed makes of it.
//! - [`score`] judges a run from what the building recorded.
//! - [`check`] proves a task can be solved, and that the shortcuts fail.
//! - [`trials`] runs a model through tasks and keeps every result.
//! - [`report`] adds results up, in a terminal, as JSON and as a page.
//! - [`app`] is all of that in a browser window, for whoever wants one.
//!
//! The building's clock moves only when the agent waits, so the same calls
//! on the same building and seed give the same answers every time.

pub mod api;
pub mod app;
pub mod check;
mod http;
pub mod mcp;
pub mod model;
pub mod names;
pub mod ollama;
pub mod report;
pub mod score;
pub mod station;
pub mod task;
pub mod tools;
pub mod trials;

use bask_sim::Package;
use std::path::Path;

/// Buildings the Bench has and the Sim's app doesn't: too many
/// controllers to be worth a window.
const BUILDINGS: &[&str] = &[include_str!(
    "../../../tasks/buildings/mid-rise-office.toml"
)];

/// Every built-in building: the Sim's, then the Bench's own.
pub fn buildings() -> Vec<Package> {
    let mut all = Package::builtin();
    all.extend(
        BUILDINGS.iter().map(|text| {
            Package::parse(text).unwrap_or_else(|e| panic!("a built-in building: {e}"))
        }),
    );
    all
}

/// A built-in building by its id, or a package file by its path. A
/// package dropped in the Sim's own folder is never picked up here: a run
/// names exactly the building it was made on.
pub fn building(which: &str) -> Result<Package, String> {
    if which.ends_with(".toml") {
        return Package::load(Path::new(which));
    }
    let all = buildings();
    let ids: Vec<String> = all.iter().map(|p| p.id.clone()).collect();
    all.into_iter()
        .find(|p| p.id == which)
        .ok_or_else(|| format!("no building {which:?}: there's {}", ids.join(", ")))
}
