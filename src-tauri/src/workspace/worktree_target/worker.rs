use std::collections::BTreeSet;

use lynx_core::changes::turn_changes::{self, TurnChanges, TurnSnapshot, TurnWindow};
use lynx_core::git::land::land_branch;

use lynx_server::rpc::Operation;

use super::{WorktreeTarget, rpc};

impl WorktreeTarget {
    pub(crate) fn land(self, into: Self) -> Result<String, String> {
        match (self, into) {
            (Self::Local(from), Self::Local(into)) => {
                land_branch(&from, &into).map_err(|error| error.to_string())
            }
            (Self::Remote(from_host, from, _), Self::Remote(into_host, into, endpoint))
                if from_host.id == into_host.id =>
            {
                rpc(&endpoint, &into, Operation::Land { from: from.checkout }).map_err(|error| error.to_string())
            }
            _ => Err("Land the worker on its own host and repository first. Lynx will not copy changes between hosts.".to_owned()),
        }
    }

    pub(crate) fn begin_turn(&self) -> Result<TurnSnapshot, String> {
        match self {
            Self::Local(root) => {
                turn_changes::capture(root, &BTreeSet::new()).map_err(|error| error.to_string())
            }
            Self::Remote(_, workspace, endpoint) => {
                rpc(endpoint, workspace, Operation::BeginTurn).map_err(|error| error.to_string())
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
            Self::Remote(_, workspace, endpoint) => rpc(
                endpoint,
                workspace,
                Operation::EndTurn {
                    begin: begin.clone(),
                    window,
                },
            )
            .map_err(|error| error.to_string()),
        }
    }
}
