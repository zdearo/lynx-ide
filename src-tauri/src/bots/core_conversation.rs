//! Removes a bot's conversation from the chat core: its process, queue, history and Claude's transcript.

use std::path::Path;

use crate::agents::session_title::{find_transcript, is_plain};
use crate::chat::chat_history::ChatHistory;
use crate::chat::chat_queue::ChatQueue;
use crate::chat::chat_sessions::ChatSessions;
use crate::persistence::DatabaseError;

/// `projects` is where Claude keeps its transcripts.
pub fn forget(
    history: &ChatHistory,
    sessions: &ChatSessions,
    queue: &ChatQueue,
    projects: Option<&Path>,
    conversation: &str,
) -> Result<(), DatabaseError> {
    // Ended first, so it writes nothing after its transcript is gone.
    sessions.close(conversation);
    queue.forget(conversation);
    let agent_session = history.agent_session(conversation)?;
    history.delete(conversation)?;
    // shortcut: transcripts a conversation left behind when it started over stay until Claude's own
    // cleanup (30 days); keep every id if that is too long.
    let transcript = projects
        .zip(agent_session.filter(|id| is_plain(id)))
        .and_then(|(projects, id)| find_transcript(projects, &format!("{id}.jsonl")));
    if let Some(path) = transcript
        && let Err(error) = std::fs::remove_file(&path)
    {
        log::error!("could not remove a bot's transcript: {error}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{Database, NewChatMessage};

    #[test]
    fn a_deleted_conversation_takes_its_history_queue_and_transcript_only() {
        let folder = tempfile::tempdir().expect("folder");
        let database = Database::open(&folder.path().join("app.db")).expect("database");
        let history = ChatHistory::new(database);
        let projects = folder.path().join("projects");
        let project = projects.join("-bots-ada");
        std::fs::create_dir_all(&project).expect("project");
        for (conversation, agent_session) in [("bot:ada:one", "s-one"), ("bot:ada:two", "s-two")] {
            history
                .sent(&NewChatMessage {
                    chat: conversation,
                    worktree: "/bots/ada",
                    agent: "claude",
                    model: None,
                    effort: None,
                    mode: None,
                    text: "hi",
                    images: &[],
                    at: 0,
                })
                .expect("message");
            history
                .keep_agent_session(conversation, agent_session)
                .expect("session");
            std::fs::write(project.join(format!("{agent_session}.jsonl")), "{}").expect("file");
        }
        let ids = history
            .database()
            .chats_starting_with("bot:ada:")
            .expect("ids");
        assert_eq!(ids.len(), 2);

        let sessions = ChatSessions::new(folder.path().to_owned(), |_, _| {});
        forget(
            &history,
            &sessions,
            &ChatQueue::default(),
            Some(&projects),
            "bot:ada:one",
        )
        .expect("forget");

        assert!(!history.contains("bot:ada:one") && history.contains("bot:ada:two"));
        assert!(!project.join("s-one.jsonl").exists());
        assert!(project.join("s-two.jsonl").exists());
    }
}
