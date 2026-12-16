//! Who a terminal session belongs to in the team. The terminal never reads the team: it asks through
//! `SessionMembers`, which the team implements.

use crate::agents::harness::HarnessId;

/// The member a new session is for. The caller chooses it; the default for a person's terminal is `Loose`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Owner {
    /// A member that exists already. The session becomes its session.
    Member(String),
    /// Nobody yet. The team gets a member for the session, in the worktree it runs in.
    Loose,
    /// Not a team member at all: a bot's command runs in a terminal of its own.
    None,
}

/// What the team does with a session. Errors say why the team refused, and the session is not started.
pub trait SessionMembers: Send + Sync {
    /// Desktop-owned metadata, never sourced from the command line or hook payload.
    fn launch_member(&self, _member_id: &str) -> Option<(String, String)> {
        None
    }
    /// Gives the session to a member that exists, in place of the one it had.
    fn attach(&self, member_id: &str, session: &str) -> Result<(), String>;
    /// An SSH terminal must belong to the member's actual SSH worktree.
    fn attach_in_ssh_worktree(
        &self,
        _member_id: &str,
        _session: &str,
        _worktree: &str,
    ) -> Result<(), String> {
        Err("The team cannot attach a terminal to this SSH worktree".to_owned())
    }
    /// Makes a member for a session no member holds yet. A session a member already holds is left as it is.
    fn adopt(
        &self,
        session: &str,
        worktree: &str,
        harness: Option<HarnessId>,
    ) -> Result<(), String>;
    /// Dismisses the member that holds the session, if one does.
    fn dismiss_holder(&self, session: &str) -> Result<(), String>;
}
