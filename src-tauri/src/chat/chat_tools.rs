//! What makes a chat session a session of Lynx: it reaches the hub like a terminal does, it owns
//! browser pages and emulators, and it can coordinate workers.

use std::sync::Arc;

use lynx_core::chat::opencode_environment::LYNX_CONTEXT;

use crate::agents::harness::HarnessId;
use crate::agents::hook_hub::HookHub;
use crate::browser::{PageOwner, SessionOwners};
use crate::team::team_service::TeamService;

use super::chat_sessions::{ChatAgent, ChatSessions, SessionTools};

const IMAGES_CONTEXT: &str = "The person sees images: an image you open with your read tool is \
    shown to them, and `![description](path/inside/the/worktree.png)` in your answer shows that file.\n";

pub struct ChatTools {
    hub: HookHub,
    owners: SessionOwners,
    team: Arc<TeamService>,
    executable: Option<String>,
    team_changed: Box<dyn Fn() + Send + Sync>,
}

impl ChatTools {
    pub fn new(
        hub: HookHub,
        owners: SessionOwners,
        team: Arc<TeamService>,
        executable: Option<String>,
        team_changed: Box<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self {
            hub,
            owners,
            team,
            executable,
            team_changed,
        }
    }

    /// Gives a conversation that is about to coordinate its place in the worktree's team.
    pub fn join_team(&self, sessions: &ChatSessions, session: &str) {
        let Some((worktree, agent)) = sessions.origin(session) else {
            return;
        };
        let held = self.team.members().is_ok_and(|members| {
            members
                .iter()
                .any(|member| member.session_id.as_deref() == Some(session))
        });
        // An existing member keeps what the person chose for it.
        if held {
            return;
        }
        let harness = match agent {
            ChatAgent::Claude => HarnessId::Claude,
            ChatAgent::Codex => HarnessId::Codex,
            ChatAgent::Opencode => HarnessId::Opencode,
        };
        let joined = self
            .team
            .adopt_session(session, &worktree, Some(harness))
            .and_then(|member| self.team.set_orchestrator(&member.id, true));
        match joined {
            Ok(()) => (self.team_changed)(),
            Err(error) => log::error!("a chat could not join the team: {error}"),
        }
    }
}

impl SessionTools for ChatTools {
    /// The variables the agent's process needs; the session owns pages from here on.
    fn open(&self, session: &str, worktree: &str) -> Vec<(String, String)> {
        self.owners.set(
            session,
            PageOwner::Workspace {
                worktree_path: worktree.to_owned(),
            },
        );
        // The hub runs tools only for sessions it knows. The hooks the user's agent fires from this
        // process are accepted and dropped: the protocol already says what the agent does.
        self.hub.register_sink(session, Arc::new(|_| true));
        self.hub.session_env(session)
    }

    /// What the agent is told about Lynx, with the command the tools run by.
    fn context(&self) -> String {
        let tools = self.executable.as_ref().map(|executable| {
            format!(
                "The Lynx tools (workers, browser, Android emulator) run from your shell: \
                 `\"{executable}\" --cli list` lists them.\n"
            )
        });
        format!(
            "{LYNX_CONTEXT}{}{IMAGES_CONTEXT}",
            tools.unwrap_or_default()
        )
    }

    /// The process of a worker ended: it owns nothing more. Its member stays.
    fn release(&self, session: &str) {
        self.owners.remove(session);
        self.hub.unregister(session);
    }

    /// The conversation was deleted: its member goes, unless workers still answer to it.
    fn forget(&self, session: &str) {
        self.owners.remove(session);
        self.hub.unregister(session);
        let members = self.team.members().unwrap_or_default();
        let Some(member) = members
            .iter()
            .find(|member| member.session_id.as_deref() == Some(session))
        else {
            return;
        };
        let leads = members
            .iter()
            .any(|other| other.parent_id.as_deref() == Some(member.id.as_str()));
        if !leads {
            match self.team.dismiss_member(&member.id) {
                Ok(_) => (self.team_changed)(),
                Err(error) => log::error!("could not dismiss a chat's member: {error}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::persistence::AppDatabase;

    #[test]
    fn the_hub_runs_tools_for_an_open_chat_and_not_for_a_deleted_one() {
        let home = tempfile::tempdir().expect("temp dir");
        let database = AppDatabase::open(&home.path().join("app.db")).expect("database");
        let team = Arc::new(TeamService::new(database.shared(), Box::new(|_| true)));
        let hub = HookHub::start(home.path());
        let tools = ChatTools::new(
            hub.clone(),
            SessionOwners::default(),
            team,
            None,
            Box::new(|| {}),
        );
        let call = || hub.call_registered_tool("c", "lynx_team_read", json!({}));

        tools.open("c", "/w");
        // Known: all that is missing here is the app's tool handler.
        assert_eq!(call(), Err("503 Service Unavailable"));
        tools.forget("c");
        assert_eq!(call(), Err("404 Not Found"));
    }
}
