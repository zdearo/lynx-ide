//! Orchestration's part of the app: how workers reach terminals, worktrees and conversations. The rules
//! and the tools are shared with a host, in `lynx_core::orchestration`.

pub mod agent_wake;
pub mod host;
pub mod router;

#[cfg(test)]
pub use lynx_core::orchestration::service_tests;
pub use lynx_core::orchestration::{
    bot_work, member_queries, reports, service, tools, worker_progress,
};
