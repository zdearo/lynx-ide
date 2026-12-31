mod output_coalescer;
mod shell_resolution;
pub(crate) mod ssh_workspace;
mod terminal_error;
mod terminal_view_lease;

pub mod daemon_host;
pub mod daemon_pty;
pub mod foreground_job;
pub mod output_channels;
pub use lynx_core::agents::pasted_text;
pub(crate) mod remote_pty;
pub mod session_members;
pub mod session_records;
pub mod terminal_commands;
pub mod terminal_events;
pub mod terminal_manager;
pub mod terminal_session;

#[cfg(all(test, unix))]
mod session_member_tests;
#[cfg(all(test, unix))]
mod terminal_daemon_tests;
#[cfg(all(test, unix))]
mod terminal_manager_tests;
#[cfg(all(test, unix))]
mod terminal_perf_tests;
#[cfg(test)]
mod terminal_test_support;
#[cfg(all(test, windows))]
mod windows_foreground_tests;
#[cfg(all(test, windows))]
mod windows_terminal_tests;

pub use shell_resolution::Shell;
pub use terminal_error::TerminalError;
