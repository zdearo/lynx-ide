//! The workers of a chat: a conversation of their own over the same protocols, that lives for one task.
//! The transcript stays, tied to the chat that started it, so the screen can draw it and the coordinator can restore it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::agents::activity::AgentStatus;
use lynx_core::chat::{ChatEvent, ChatMode};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use super::chat_commands::ChatSessionEvent;
use super::chat_history::{self, ChatHistory};
use super::chat_sessions::{ChatAgent, ChatChoice, ChatSessions};
use crate::orchestration::service::Orchestration;
use crate::persistence::{DatabaseError, NewChatMessage};
use crate::team::team_model::Outcome;

/// Every worker session starts with it; a terminal session never does.
pub const PREFIX: &str = "worker-";

/// The longest final answer kept as the report, in characters.
const MAX_REPORT: usize = 4_000;

/// A worker began: the screen puts it in the conversation that started it.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ChatWorkerStarted {
    pub parent: String,
    pub session: String,
    pub member: String,
    pub role: String,
    pub agent: String,
    pub worktree: String,
    pub model: Option<String>,
    /// What it was told, as its first message.
    pub text: String,
    pub at: f64,
}

pub struct WorkerSpec<'a> {
    pub parent: &'a str,
    pub member: &'a str,
    pub role: &'a str,
    pub worktree: &'a str,
    pub agent: ChatAgent,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub text: &'a str,
    /// Takes up the member's earlier worker instead of starting from nothing.
    pub restore: bool,
}

struct Run {
    status: AgentStatus,
    /// The text since the last tool call: at the end of the turn, the answer.
    said: String,
    /// Its turn or process is over, so closing it cuts nothing.
    ended: bool,
}

#[derive(Default)]
pub struct WorkerRuns {
    runs: Mutex<HashMap<String, Run>>,
}

impl WorkerRuns {
    pub fn running(&self, session: &str) -> bool {
        lock(&self.runs).contains_key(session)
    }

    pub fn status(&self, session: &str) -> Option<AgentStatus> {
        lock(&self.runs).get(session).map(|run| run.status)
    }

    pub fn said(&self, session: &str) -> Option<String> {
        lock(&self.runs).get(session).map(|run| run.said.clone())
    }

    /// The person answered what it asked.
    pub fn resumed(&self, session: &str) {
        if let Some(run) = lock(&self.runs).get_mut(session) {
            run.status = AgentStatus::Working;
        }
    }

    fn open(&self, session: &str) {
        lock(&self.runs).insert(
            session.to_owned(),
            Run {
                status: AgentStatus::Working,
                said: String::new(),
                ended: false,
            },
        );
    }

    /// Forgets the run; true when that cut its turn in the middle.
    fn drop_run(&self, session: &str) -> bool {
        lock(&self.runs)
            .remove(session)
            .is_some_and(|run| !run.ended)
    }

    /// Notes what the event says of a worker; true when its turn or its process just ended.
    fn note(&self, session: &str, event: &ChatEvent) -> bool {
        let mut runs = lock(&self.runs);
        let Some(run) = runs.get_mut(session) else {
            return false;
        };
        match event {
            ChatEvent::Message { text } => run.said.push_str(text),
            ChatEvent::Tool(_) => run.said.clear(),
            ChatEvent::Permission { .. } | ChatEvent::Question { .. } => {
                run.status = AgentStatus::NeedsYou;
            }
            ChatEvent::TurnEnded { .. } | ChatEvent::Failed { .. } | ChatEvent::Closed => {
                run.ended = true;
                return true;
            }
            ChatEvent::Thought { .. } | ChatEvent::TurnStarted | ChatEvent::Background { .. } => {}
        }
        false
    }
}

/// Starts the worker of `spec` and sends it its task. Returns its session.
pub fn start(app: &AppHandle, spec: WorkerSpec) -> Result<String, String> {
    let history = app.state::<Arc<ChatHistory>>();
    let runs = app.state::<Arc<WorkerRuns>>();
    let fail = |error: &dyn std::fmt::Display| error.to_string();
    let earlier = if spec.restore {
        let found = history
            .worker_of(spec.parent, spec.member)
            .map_err(|error| fail(&error))?;
        Some(found.ok_or("This member has no earlier worker to restore.")?)
    } else {
        None
    };
    let session = earlier.as_ref().map_or_else(
        || format!("{PREFIX}{}", uuid::Uuid::new_v4()),
        |(id, _)| id.clone(),
    );
    let resume = earlier.and_then(|(_, agent_session)| agent_session);
    let mode = record_start(
        app,
        ChatWorkerStarted {
            parent: spec.parent.to_owned(),
            session: session.clone(),
            member: spec.member.to_owned(),
            role: spec.role.to_owned(),
            agent: spec.agent.name().to_owned(),
            worktree: spec.worktree.to_owned(),
            model: spec.model.clone(),
            text: spec.text.to_owned(),
            at: 0.0,
        },
        spec.effort.as_deref(),
    )?;
    runs.open(&session);
    let choice = ChatChoice {
        model: spec.model,
        effort: spec.effort,
        mode,
    };
    let sessions = app.state::<Arc<ChatSessions>>();
    if let Err(error) = sessions.send(
        &session,
        spec.worktree,
        spec.agent,
        choice,
        resume.as_deref(),
        spec.text.to_owned(),
    ) {
        let message = error.to_string();
        runs.drop_run(&session);
        sessions.end(&session);
        show(
            app,
            &session,
            ChatEvent::Failed {
                message: message.clone(),
            },
        );
        return Err(message);
    }
    Ok(session)
}

/// Saves the conversation of a worker that began, here or on a host, and tells the screen. Returns
/// the permissions it runs with, its coordinator's.
pub fn record_start(
    app: &AppHandle,
    mut started: ChatWorkerStarted,
    effort: Option<&str>,
) -> Result<Option<ChatMode>, String> {
    let history = app.state::<Arc<ChatHistory>>();
    let fail = |error: DatabaseError| error.to_string();
    let mode = history.mode(&started.parent).map_err(fail)?;
    let at = chat_history::now();
    started.at = at as f64;
    history
        .sent(&NewChatMessage {
            chat: &started.session,
            worktree: &started.worktree,
            agent: &started.agent,
            model: started.model.as_deref(),
            effort,
            mode,
            text: &started.text,
            images: &[],
            at,
        })
        .map_err(fail)?;
    history
        .worker_started(
            &started.parent,
            &started.session,
            &started.member,
            &started.role,
        )
        .map_err(fail)?;
    if let Err(error) = started.emit(app) {
        log::error!("could not show a worker: {error}");
    }
    Ok(mode)
}

/// Types into a worker that is still there.
pub fn send(app: &AppHandle, session: &str, text: &str) -> Result<(), String> {
    let sessions = app.state::<Arc<ChatSessions>>();
    sessions
        .follow_up(session, text)
        .map_err(|error| error.to_string())?;
    app.state::<Arc<WorkerRuns>>().resumed(session);
    Ok(())
}

/// Ends a worker's process. Its transcript stays.
pub fn stop(app: &AppHandle, session: &str) {
    let cut = app.state::<Arc<WorkerRuns>>().drop_run(session);
    app.state::<Arc<ChatSessions>>().end(session);
    // Cut in the middle of its turn: nothing else would tell the screen.
    if cut {
        show(app, session, ChatEvent::Closed);
    }
}

fn show(app: &AppHandle, session: &str, event: ChatEvent) {
    if let Err(error) = app.state::<Arc<ChatHistory>>().record(session, &event) {
        log::error!("could not save a worker's event: {error}");
    }
    let event = ChatSessionEvent {
        session: session.to_owned(),
        event,
    };
    if let Err(error) = event.emit(app) {
        log::error!("could not send a worker's event: {error}");
    }
}

/// Called with every chat event. A worker's turn that ends reports its last words, and the worker is gone.
pub fn observe(app: &AppHandle, session: &str, event: &ChatEvent) {
    let Some(runs) = app.try_state::<Arc<WorkerRuns>>() else {
        return;
    };
    if !runs.note(session, event) {
        return;
    }
    let (app, session, event) = (app.clone(), session.to_owned(), event.clone());
    // Off the protocol's own thread, which ending the session waits for.
    std::thread::spawn(move || finish(&app, &session, &event));
}

fn finish(app: &AppHandle, session: &str, event: &ChatEvent) {
    let runs = app.state::<Arc<WorkerRuns>>();
    let Some(said) = runs.said(session) else {
        return;
    };
    let orchestration = app.state::<Arc<Orchestration>>();
    let report = match event {
        ChatEvent::TurnEnded { stop_reason } if stop_reason != "cancelled" => Some(verdict(&said)),
        ChatEvent::Failed { message } => Some((Outcome::Failed, message.clone())),
        _ => None,
    };
    if let Some((outcome, summary)) = report
        && let Err(error) = orchestration.report(session, outcome, &summary)
    {
        log::info!("a worker's turn was not reported: {error}");
    }
    stop(app, session);
    // A turn that ended without a report, a cancel or a dead process, is said to the coordinator.
    if let Err(error) = orchestration.worker_status_changed(session) {
        log::error!("could not note that a worker ended: {error}");
    }
}

/// The report its final answer makes.
fn verdict(said: &str) -> (Outcome, String) {
    let said = said.trim();
    let outcome = if said.starts_with("FAILED") {
        Outcome::Failed
    } else {
        Outcome::Done
    };
    let summary: String = said.chars().take(MAX_REPORT).collect();
    if summary.is_empty() {
        (
            Outcome::Done,
            "Finished without a written answer.".to_owned(),
        )
    } else {
        (outcome, summary)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_words_of_the_turn_are_the_report() {
        let runs = WorkerRuns::default();
        runs.open("worker-a");
        let say = |text: &str| runs.note("worker-a", &ChatEvent::Message { text: text.into() });
        say("Let me look.");
        runs.note("worker-a", &ChatEvent::Tool(Default::default()));
        say("12 files.");
        assert!(runs.note(
            "worker-a",
            &ChatEvent::TurnEnded {
                stop_reason: "end_turn".into()
            }
        ));
        let said = runs.said("worker-a").expect("running");
        assert_eq!(verdict(&said), (Outcome::Done, "12 files.".to_owned()));
        assert_eq!(verdict("FAILED: no access").0, Outcome::Failed);
        // Closing a finished worker must not read as stopping it.
        assert!(!runs.drop_run("worker-a"));
    }
}
