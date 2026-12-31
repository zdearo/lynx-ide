//! The app's side of the orchestration: its terminals, waking agents and routing tool calls. The rules
//! and the tools are in `lynx_core::orchestration`.

pub mod agent_wake;
pub mod host;
pub mod router;

#[cfg(test)]
pub use lynx_core::orchestration::service_tests;
pub use lynx_core::orchestration::{
    bot_work, member_queries, reports, service, tools, worker_progress,
};
