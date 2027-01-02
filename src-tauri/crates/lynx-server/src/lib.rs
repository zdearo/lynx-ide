pub mod bot_rpc;
pub mod protocol;
pub mod rpc;

pub const RELEASE: &str = env!("CARGO_PKG_VERSION");
/// Outside the Linux-only daemon: the app on any system compares it with a host's.
pub const DAEMON_VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), "+stream-backpressure");

#[cfg(target_os = "linux")]
pub mod bot_daemon;
#[cfg(target_os = "linux")]
pub mod bot_tools;
#[cfg(target_os = "linux")]
pub mod browser_daemon;
#[cfg(target_os = "linux")]
pub mod browser_tools;
#[cfg(target_os = "linux")]
mod chat_host;
#[cfg(unix)]
#[cfg(target_os = "linux")]
mod checkout;
#[cfg(target_os = "linux")]
pub mod ports;
#[cfg(target_os = "linux")]
pub mod stdio;
#[cfg(target_os = "linux")]
pub mod terminal_daemon;
