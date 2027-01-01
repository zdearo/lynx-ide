//! What happened in this host's conversations, numbered, and what of it is not saved yet.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use lynx_core::chat::ChatEvent;
use lynx_core::chat::chat_dispatch::{ChatHost, PromptText};
use lynx_core::chat::chat_history::shown_in;
use lynx_core::chat::chat_queue::{Outgoing, QueuedMessage};
use lynx_core::chat::worker_runs::{self, WorkerStarted};
use lynx_core::orchestration::service::Orchestration;
use lynx_core::team::team_model::Outcome;
use uuid::Uuid;

use crate::bot_rpc::{Cursor, HostEvent, HostEvents, HostUpdate};

/// Events kept for a desktop that was away. One that missed more reads the conversations again.
const KEPT: usize = 5_000;

#[derive(Default)]
struct Live {
    busy: bool,
    /// The agent's own background tasks.
    background: Vec<String>,
    /// The workers at work for this conversation, as (session, role).
    workers: Vec<(String, String)>,
    /// The conversation that started it, when it is a worker.
    parent: Option<String>,
    /// The block of text still streaming: history saves it only when it ends.
    partial: Option<ChatEvent>,
    /// Permissions and questions nobody answered. They never expire.
    asked: Vec<ChatEvent>,
}

impl Live {
    fn tasks(&self) -> Vec<String> {
        let roles = self.workers.iter().map(|(_, role)| role.clone());
        self.background.iter().cloned().chain(roles).collect()
    }
}

struct State {
    epoch: Uuid,
    seq: u64,
    kept: VecDeque<HostEvent>,
    live: HashMap<String, Live>,
}

pub(super) struct HostLog {
    state: Mutex<State>,
    changed: Condvar,
    pub(super) orchestration: OnceLock<Arc<Orchestration>>,
    pub(super) channels: OnceLock<Take>,
}

/// Answers a queued message itself, or gives it back.
type Take = Box<dyn Fn(&str, Outgoing) -> Option<Outgoing> + Send + Sync>;

impl Default for HostLog {
    fn default() -> Self {
        Self {
            state: Mutex::new(State {
                epoch: Uuid::new_v4(),
                seq: 0,
                kept: VecDeque::new(),
                live: HashMap::new(),
            }),
            changed: Condvar::new(),
            orchestration: OnceLock::new(),
            channels: OnceLock::new(),
        }
    }
}

impl HostLog {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn push(&self, state: &mut State, session: &str, update: HostUpdate) {
        let parent = state.live.get(session).and_then(|live| live.parent.clone());
        state.seq += 1;
        state.kept.push_back(HostEvent {
            seq: state.seq,
            session: session.to_owned(),
            parent,
            update,
        });
        while state.kept.len() > KEPT {
            state.kept.pop_front();
        }
        self.changed.notify_all();
    }

    /// What the saved transcript of `session` does not say yet, and the point of the log it is at.
    pub(super) fn pending(&self, session: &str) -> (Vec<ChatEvent>, Cursor) {
        let state = self.state();
        let mut pending = Vec::new();
        if let Some(live) = state.live.get(session) {
            if live.busy {
                pending.push(ChatEvent::TurnStarted);
                pending.extend(live.partial.clone());
                pending.extend(live.asked.iter().cloned());
            }
            let tasks = live.tasks();
            if !tasks.is_empty() {
                pending.push(ChatEvent::Background { tasks });
            }
        }
        let cursor = Cursor {
            epoch: state.epoch,
            seq: state.seq,
        };
        (pending, cursor)
    }

    pub(super) fn since(&self, epoch: Option<Uuid>, after: u64, wait: Duration) -> HostEvents {
        let mut state = self.state();
        let known = epoch == Some(state.epoch) && after <= state.seq;
        if known && after == state.seq {
            state = self
                .changed
                .wait_timeout_while(state, wait, |state| state.seq == after)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        let first = state.kept.front().map_or(state.seq + 1, |event| event.seq);
        let reset = epoch.is_some() && (!known || after + 1 < first);
        let items = if reset || epoch.is_none() {
            Vec::new()
        } else {
            let seen = state.kept.partition_point(|event| event.seq <= after);
            state.kept.range(seen..).cloned().collect()
        };
        HostEvents {
            cursor: Cursor {
                epoch: state.epoch,
                seq: state.seq,
            },
            reset,
            items,
        }
    }

    fn drop_worker(&self, state: &mut State, worker: &str) {
        let found = state.live.iter_mut().find_map(|(parent, live)| {
            let index = live.workers.iter().position(|(id, _)| id == worker)?;
            live.workers.remove(index);
            Some((parent.clone(), live.tasks()))
        });
        if let Some((parent, tasks)) = found {
            let event = ChatEvent::Background { tasks };
            self.push(state, &parent, HostUpdate::Event { event });
        }
    }

    /// Says something waits for the desktop in the bridge.
    pub(super) fn bridge(&self, session: &str) {
        let mut state = self.state();
        self.push(&mut state, session, HostUpdate::Bridge);
    }

    pub(super) fn answered(&self, session: &str, asked: u32) {
        if let Some(live) = self.state().live.get_mut(session) {
            live.asked.retain(|event| {
                !matches!(event, ChatEvent::Permission { id, .. } | ChatEvent::Question { id, .. } if *id == asked)
            });
        }
    }

    /// The conversations with something to answer; a worker's counts as its conversation's.
    pub(super) fn waiting(&self, prefix: &str) -> Vec<String> {
        let mut waiting: Vec<String> = self
            .state()
            .live
            .iter()
            .filter(|(_, live)| !live.asked.is_empty())
            .map(|(session, live)| live.parent.as_ref().unwrap_or(session))
            .filter(|session| session.starts_with(prefix))
            .cloned()
            .collect();
        waiting.sort();
        waiting.dedup();
        waiting
    }

    /// Keeps a worker's events going to `parent`, also after the daemon started again.
    pub(super) fn adopt(&self, worker: &str, parent: &str) {
        let mut state = self.state();
        state.live.entry(worker.to_owned()).or_default().parent = Some(parent.to_owned());
    }

    /// The workers with something to answer, of the conversations beginning with `prefix`.
    pub(super) fn asking_workers(&self, prefix: &str) -> Vec<String> {
        let state = self.state();
        let mut workers: Vec<String> = state
            .live
            .iter()
            .filter(|(_, live)| !live.asked.is_empty())
            .filter(|(_, live)| live.parent.as_ref().is_some_and(|p| p.starts_with(prefix)))
            .map(|(session, _)| session.clone())
            .collect();
        workers.sort();
        workers
    }

    pub(super) fn busy(&self) -> bool {
        self.state()
            .live
            .values()
            .any(|live| live.busy || !live.tasks().is_empty())
    }

    /// Whether any conversation beginning with `prefix` has a turn, a task or a question open.
    pub(super) fn occupied(&self, prefix: &str) -> bool {
        self.state().live.iter().any(|(session, live)| {
            session.starts_with(prefix)
                && (live.busy || !live.tasks().is_empty() || !live.asked.is_empty())
        })
    }

    pub(super) fn answering(&self, session: &str) -> bool {
        self.state().live.get(session).is_some_and(|live| live.busy)
    }

    pub(super) fn forget(&self, session: &str) {
        self.state().live.remove(session);
    }
}

impl ChatHost for HostLog {
    fn event(&self, session: &str, event: &ChatEvent) {
        let mut state = self.state();
        let live = state.live.entry(session.to_owned()).or_default();
        match event {
            ChatEvent::Message { text } => match &mut live.partial {
                Some(ChatEvent::Message { text: said }) => said.push_str(text),
                partial => *partial = Some(event.clone()),
            },
            ChatEvent::Thought { text } => match &mut live.partial {
                Some(ChatEvent::Thought { text: said }) => said.push_str(text),
                partial => *partial = Some(event.clone()),
            },
            ChatEvent::Permission { .. } | ChatEvent::Question { .. } => {
                live.partial = None;
                live.asked.push(event.clone());
            }
            ChatEvent::TurnStarted => live.busy = true,
            ChatEvent::TurnEnded { .. } | ChatEvent::Failed { .. } | ChatEvent::Closed => {
                live.busy = false;
                live.partial = None;
                live.asked.clear();
            }
            ChatEvent::Background { tasks } => live.background = tasks.clone(),
            ChatEvent::Usage(_) => {}
            ChatEvent::Tool(_)
            | ChatEvent::Speaker { .. }
            | ChatEvent::Private { .. }
            | ChatEvent::Error { .. } => {
                live.partial = None;
            }
        }
        // The agent's list does not know of the workers, which go along.
        let event = match event {
            ChatEvent::Background { .. } => ChatEvent::Background {
                tasks: live.tasks(),
            },
            event => event.clone(),
        };
        let ended = session.starts_with(worker_runs::PREFIX)
            && matches!(
                event,
                ChatEvent::TurnEnded { .. } | ChatEvent::Failed { .. } | ChatEvent::Closed
            );
        self.push(&mut state, session, HostUpdate::Event { event });
        if ended {
            self.drop_worker(&mut state, session);
        }
    }

    fn queue(&self, session: &str, queue: Vec<QueuedMessage>, sent: Option<PromptText>) {
        let mut state = self.state();
        if sent.is_some() {
            state.live.entry(session.to_owned()).or_default().busy = true;
        }
        self.push(&mut state, session, HostUpdate::Queue { queue, sent });
    }

    fn divert(&self, _session: &str, event: ChatEvent) -> Option<ChatEvent> {
        Some(event)
    }

    fn take(&self, session: &str, message: Outgoing) -> Option<Outgoing> {
        match self.channels.get() {
            Some(take) => take(session, message),
            None => Some(message),
        }
    }

    fn worker_started(&self, started: WorkerStarted) {
        let mut state = self.state();
        // A channel member's workers show as busy in its channel.
        let parent = shown_in(&started.parent);
        let worker = state.live.entry(started.session.clone()).or_default();
        worker.parent = Some(parent.clone());
        worker.busy = true;
        let live = state.live.entry(parent.clone()).or_default();
        live.workers
            .retain(|(session, _)| *session != started.session);
        live.workers
            .push((started.session.clone(), started.role.clone()));
        let tasks = live.tasks();
        let update = HostUpdate::Worker {
            started: Box::new(started),
        };
        self.push(&mut state, &parent, update);
        let event = ChatEvent::Background { tasks };
        self.push(&mut state, &parent, HostUpdate::Event { event });
    }

    fn report(&self, session: &str, failed: bool, summary: &str) -> Result<(), String> {
        let outcome = if failed {
            Outcome::Failed
        } else {
            Outcome::Done
        };
        self.orchestration
            .get()
            .ok_or("The orchestration is not ready.")?
            .report(session, outcome, summary)
            .map_err(|error| error.to_string())
    }

    fn worker_ended(&self, session: &str) -> Result<(), String> {
        self.orchestration
            .get()
            .ok_or("The orchestration is not ready.")?
            .worker_status_changed(session)
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> ChatEvent {
        ChatEvent::Message { text: text.into() }
    }

    #[test]
    fn a_reader_gets_each_event_once_and_is_told_when_it_missed_some() {
        let log = HostLog::default();
        let start = log.since(None, 0, Duration::ZERO).cursor;
        log.event("s", &said("a"));
        log.event("s", &said("b"));
        let first = log.since(Some(start.epoch), start.seq, Duration::ZERO);
        assert!(!first.reset);
        assert_eq!(first.items.len(), 2);
        let again = log.since(Some(start.epoch), first.cursor.seq, Duration::ZERO);
        assert!(!again.reset && again.items.is_empty());
        assert!(log.since(Some(Uuid::new_v4()), 0, Duration::ZERO).reset);
        for _ in 0..=KEPT {
            log.event("s", &said("c"));
        }
        assert!(log.since(Some(start.epoch), 2, Duration::ZERO).reset);
    }

    #[test]
    fn what_is_still_streaming_and_unanswered_goes_with_the_history() {
        let log = HostLog::default();
        log.queue(
            "s",
            Vec::new(),
            Some(PromptText {
                text: "hi".into(),
                images: Vec::new(),
            }),
        );
        log.event("s", &said("Hel"));
        log.event("s", &said("lo"));
        assert_eq!(log.pending("s").0, [ChatEvent::TurnStarted, said("Hello")]);
        log.event(
            "s",
            &ChatEvent::Question {
                id: 4,
                questions: Vec::new(),
            },
        );
        assert_eq!(log.waiting("s"), ["s"]);
        assert!(log.busy());
        log.answered("s", 4);
        assert!(log.waiting("s").is_empty());
        log.event(
            "s",
            &ChatEvent::TurnEnded {
                stop_reason: "end_turn".into(),
            },
        );
        assert!(log.pending("s").0.is_empty() && !log.busy());
    }
}
