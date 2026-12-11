//! The agents Lynx supports, and what this computer shows about each: whether the CLI is on the
//! PATH, and whether Lynx's hooks are in its settings. The settings screen lists the ones found
//! here with a switch, and the rest for information.

use serde::Serialize;
use specta::Type;

use super::harness::{HarnessId, executable_name, supported};
use super::hook_install::HookInstallStatus;
use super::hook_targets::HookTargets;

#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentEntry {
    pub harness: HarnessId,
    /// The CLI is on this computer's PATH.
    pub found: bool,
    /// Lynx's hooks for the agent. Installed means the agent is on: Lynx follows its sessions and
    /// offers it in the new-terminal menu.
    pub hooks: HookInstallStatus,
}

/// Every supported agent, in the order Lynx lists them.
pub fn catalog(targets: &HookTargets) -> Vec<AgentEntry> {
    supported()
        .map(|harness| AgentEntry {
            harness,
            found: on_path(executable_name(harness)),
            hooks: targets.status(harness),
        })
        .collect()
}

pub use lynx_core::process::executable_path::on_path;
