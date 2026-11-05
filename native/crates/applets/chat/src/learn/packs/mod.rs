//! The packs Learn ships with, each a module that registers its review
//! kinds and field renderers ([`super::kinds`]), its data with Learn's
//! model (`learn::pack`) and its tools (docs/learn-language-courses.md,
//! sections 3 and 6). Learn's core names none of them.

pub mod japanese;

use std::path::Path;

/// At app start: every pack's kinds and renderers, and its data when its
/// file is in the support folder (`support`: the app's).
pub fn install(support: Option<&Path>) {
    japanese::register(support);
}

/// The tools packs add (offered only while their pack is installed:
/// [`offered`]).
pub fn tools() -> Vec<crate::agent_tools::Tool> {
    japanese::tools::tools()
}

/// Whether a pack's tool is offered now: false for one whose pack's data
/// isn't installed; true for every other tool.
pub fn offered(tool: &str) -> bool {
    !japanese::tools::NAMES.contains(&tool) || learn_japanese::installed().is_some()
}

/// Why a pack's tool isn't offered, for a chat that calls it anyway.
pub fn unavailable(tool: &str) -> Option<String> {
    (!offered(tool)).then(|| format!("{tool} needs the Japanese pack's data. {}", learn_japanese::install_hint()))
}
