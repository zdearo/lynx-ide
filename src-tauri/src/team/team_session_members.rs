//! The team's side of terminal sessions: a session gets its member, or its member is dismissed with it. The
//! terminal asks through `SessionMembers`; every change tells the screen the team changed.

use std::sync::Arc;

use crate::agents::harness::{HarnessId, harness_label};
use crate::terminal::session_members::SessionMembers;

use super::team_model::NewTeamMember;
use super::team_service::TeamService;

/// Tells the screen the team changed. The app emits `TeamChanged`; tests do nothing.
pub type OnChange = Box<dyn Fn() + Send + Sync>;

pub struct TeamSessionMembers {
    service: Arc<TeamService>,
    on_change: OnChange,
}

impl TeamSessionMembers {
    pub fn new(service: Arc<TeamService>, on_change: OnChange) -> Self {
        Self { service, on_change }
    }

    fn changed(&self) {
        (self.on_change)();
    }
}

impl SessionMembers for TeamSessionMembers {
    fn attach(&self, member_id: &str, session: &str) -> Result<(), String> {
        self.service
            .set_session(member_id, Some(session))
            .map_err(|error| error.to_string())?;
        self.changed();
        Ok(())
    }

    fn adopt(
        &self,
        session: &str,
        worktree: &str,
        harness: Option<HarnessId>,
    ) -> Result<(), String> {
        // A shell's member is named "Shell"; an agent's takes the name the screen shows for the agent.
        let role = harness.map_or("Shell", harness_label).to_owned();
        self.service
            .add_member(NewTeamMember::Agent {
                role,
                harness,
                parent_id: None,
                orchestrator: false,
                task: String::new(),
                acceptance: String::new(),
                depends_on: Vec::new(),
                worktree: worktree.to_owned(),
                session_id: Some(session.to_owned()),
                key: None,
                start_when_released: false,
            })
            .map_err(|error| error.to_string())?;
        self.changed();
        Ok(())
    }

    fn dismiss_holder(&self, session: &str) -> Result<(), String> {
        let dismissed = self
            .service
            .dismiss_holder(session)
            .map_err(|error| error.to_string())?;
        if dismissed {
            self.changed();
        }
        Ok(())
    }
}
