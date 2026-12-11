pub mod empty_project;
pub mod folder_hierarchy;
pub mod linked_folder_scan;
pub mod linked_folders;
pub mod linked_projection;
pub mod registered_repos;
pub(crate) mod sidebar_icons;
pub mod workspace_commands;
pub mod workspace_events;
pub(crate) mod workspace_models;
pub mod workspace_service;
pub(crate) mod worktree_target;

#[cfg(test)]
mod workspace_service_tests;

#[cfg(test)]
mod linked_folders_tests;
