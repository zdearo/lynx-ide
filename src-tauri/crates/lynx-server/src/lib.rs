pub mod bot_rpc;
pub mod protocol;
pub mod rpc;

pub const RELEASE: &str = env!("CARGO_PKG_VERSION");

#[cfg(target_os = "linux")]
pub mod bot_daemon;
mod chat_host;
#[cfg(unix)]
mod chat_workers;
#[cfg(target_os = "linux")]
mod checkout;
#[cfg(target_os = "linux")]
pub mod ports;
#[cfg(target_os = "linux")]
pub mod stdio;
#[cfg(target_os = "linux")]
pub mod terminal_daemon;
