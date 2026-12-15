pub(crate) mod window_commands;
mod window_error;
mod window_events;
mod window_host;
mod window_labels;
mod window_models;
mod window_ownership;
mod window_registry;
mod window_service;
mod window_store;

pub use window_commands::*;
pub use window_error::WindowError;
pub use window_events::{WINDOWS_CHANGED_EVENT, on_window_closed, on_window_event};
pub use window_host::{WindowGeometry, focus_existing};
pub use window_labels::{
    MAIN_WINDOW_LABEL, WORK_WINDOW_PREFIX, is_app_window, is_work_window_label,
    new_work_window_label, work_window_url,
};
pub use window_models::{WindowClaim, WindowClaimKind, WindowInfo, WindowSnapshot};
pub use window_ownership::{
    OwnershipContextSource, WindowOwnershipContext, owner_of_bot, owner_of_project,
    owner_of_workspace, owner_of_worktree, resolve_claim_owner, resolve_terminal_owner,
};
pub use window_registry::WINDOW_READY_TIMEOUT;
pub use window_service::WindowService;

#[cfg(test)]
mod window_registry_tests;
