//! Validated, reviewable edits to private source snapshots.
//! Callers own consent. Verification runs in isolated Docker deployments.
pub mod advice;
mod config_schema;
mod diff;
mod edits;
mod history;
pub mod project_tests;
mod proposal;
#[cfg(test)]
mod tests;

pub use config_schema::validate_schema;
pub use history::{Engine, Patch};
pub use proposal::{Change, INSTRUCTIONS, Proposal, parse, schema};
