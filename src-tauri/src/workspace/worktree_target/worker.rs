use std::collections::BTreeSet;

use lynx_core::changes::turn_changes::{self, TurnChanges, TurnSnapshot, TurnWindow};
use lynx_core::git::land::land_branch;

use crate::agents::harness::HarnessId;
use crate::remote::worker;

use super::WorktreeTarget;

impl WorktreeTarget {
    pub(crate) fn land(self, into: Self) -> Result<String, String> {
        match (self, into) {
            (Self::Local(from), Self::Local(into)) => {
                land_branch(&from, &into).map_err(|error| error.to_string())
            }
            (Self::Remote(from_host, from, _), Self::Remote(into_host, into, _))
                if from_host.id == into_host.id =>
            {
                worker::land(&from_host.alias, &from.checkout, &into.checkout)
            }
            _ => Err("Land the worker on its own host and repository first. Lynx will not copy changes between hosts.".to_owned()),
        }
    }

    pub(crate) fn remote_agent_available(&self, harness: HarnessId) -> Result<Option<()>, String> {
        match self {
            Self::Local(_) => Ok(None),
            Self::Remote(host, workspace, _) => {
                worker::check(&host.alias, &workspace.checkout, harness).map(Some)
            }
        }
    }

    pub(crate) fn begin_turn(&self) -> Result<TurnSnapshot, String> {
        match self {
            Self::Local(root) => {
                turn_changes::capture(root, &BTreeSet::new()).map_err(|error| error.to_string())
            }
            Self::Remote(host, workspace, _) => {
                worker::begin_turn(&host.alias, &workspace.checkout)
            }
        }
    }

    pub(crate) fn end_turn(
        &self,
        begin: &TurnSnapshot,
        window: TurnWindow,
    ) -> Result<TurnChanges, String> {
        match self {
            Self::Local(root) => {
                turn_changes::summarize(root, begin, window).map_err(|error| error.to_string())
            }
            Self::Remote(host, workspace, _) => {
                worker::end_turn(&host.alias, &workspace.checkout, begin, window)
            }
        }
    }
}
