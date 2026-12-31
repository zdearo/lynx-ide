//! The team: the members of each worktree, who orchestrates whom, and the lines of conversation between
//! them. Its rules are enforced here and in the store, not in the screen.

pub(crate) mod role_catalog;
pub mod team_commands;
pub mod team_events;
pub mod team_role_profiles;
pub mod team_session_members;

pub use lynx_core::team::{team_error, team_model, team_service};

#[cfg(test)]
mod team_service_tests;
#[cfg(all(test, unix))]
mod team_session_tests;
