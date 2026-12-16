//! The team's side of terminal sessions: a session gets its member, or its member is dismissed with it. The
//! terminal asks through `SessionMembers`; every change tells the screen the team changed.

use std::sync::{Arc, OnceLock};

use crate::agents::harness::HarnessId;
use crate::browser::BrowserService;
use crate::terminal::session_members::SessionMembers;

use super::team_service::TeamService;

/// Tells the screen the team changed. The app emits `TeamChanged`; tests do nothing.
pub type OnChange = Box<dyn Fn() + Send + Sync>;

/// The browser service the terminal lifecycle tells when a session ends. Set once by the app
/// through `AppWorkers::new`, so closing a terminal tab also drops its browser selections, owned
/// tabs and shares without the team depending on the browser at construction time.
static BROWSER: OnceLock<Arc<BrowserService>> = OnceLock::new();

pub fn attach_browser(service: Arc<BrowserService>) {
    let _ = BROWSER.set(service);
}

fn browser() -> Option<&'static Arc<BrowserService>> {
    BROWSER.get()
}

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

    fn forget_session(&self, session: &str) {
        if let Some(browser) = browser() {
            browser.forget_session(session);
        }
    }
}

impl SessionMembers for TeamSessionMembers {
    fn launch_member(&self, member_id: &str) -> Option<(String, String)> {
        self.service
            .member(member_id)
            .ok()
            .map(|member| (member.role, member.worktree))
    }
    fn attach(&self, member_id: &str, session: &str) -> Result<(), String> {
        let previous = self.service.members().ok().and_then(|members| {
            members
                .into_iter()
                .find(|member| member.id == member_id)
                .and_then(|member| member.session_id)
        });
        self.service
            .set_session(member_id, Some(session))
            .map_err(|error| error.to_string())?;
        if let Some(previous) = previous
            && previous.as_str() != session
        {
            self.forget_session(&previous);
        }
        self.changed();
        Ok(())
    }

    fn attach_in_ssh_worktree(
        &self,
        member_id: &str,
        session: &str,
        worktree: &str,
    ) -> Result<(), String> {
        let previous = self.service.members().ok().and_then(|members| {
            members
                .into_iter()
                .find(|member| member.id == member_id)
                .and_then(|member| member.session_id)
        });
        self.service
            .set_session_for_worktree(member_id, Some(session), Some(worktree))
            .map_err(|error| error.to_string())?;
        if let Some(previous) = previous
            && previous.as_str() != session
        {
            self.forget_session(&previous);
        }
        self.changed();
        Ok(())
    }

    fn adopt(
        &self,
        session: &str,
        worktree: &str,
        harness: Option<HarnessId>,
    ) -> Result<(), String> {
        self.service
            .adopt_session(session, worktree, harness)
            .map_err(|error| error.to_string())?;
        self.changed();
        Ok(())
    }

    fn dismiss_holder(&self, session: &str) -> Result<(), String> {
        // Forget the session while its member may still be in the database, so its shares are
        // dropped by both session and member. The browser service also works after removal.
        self.forget_session(session);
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
