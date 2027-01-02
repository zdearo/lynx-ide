//! Conversations that run on an SSH host. The host's process owns them; this side sends commands,
//! follows the numbered log and takes it up again after the connection drops.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use lynx_server::protocol::{
    ChatAction, ChatCommand, ChatRecord, Message, STREAM_WINDOW, ServerEvent,
};

use crate::remote::server_connection::Endpoint;

const POLL: Duration = Duration::from_millis(50);
const OFFLINE_WAIT: Duration = Duration::from_millis(500);

/// Takes each record once, in order, as `(conversation, record)`.
pub type Deliver = Arc<dyn Fn(&str, ChatRecord) + Send + Sync>;

pub struct RemoteChats {
    deliver: Deliver,
    followed: Arc<Mutex<HashMap<String, mpsc::Sender<ChatCommand>>>>,
}

impl RemoteChats {
    pub fn new(deliver: Deliver) -> Self {
        Self {
            deliver,
            followed: Arc::default(),
        }
    }

    /// Queues `command` for the conversation, following it from `after_seq` if it is not already.
    /// It is kept until the host has it, so being offline only delays it.
    pub(crate) fn command(
        &self,
        session: &str,
        endpoint: &Arc<Endpoint>,
        after_seq: u64,
        command: ChatCommand,
    ) {
        let mut followed = lock(&self.followed);
        let command = match followed.get(session) {
            Some(commands) => match commands.send(command) {
                Ok(()) => return,
                Err(ended) => ended.0,
            },
            None => command,
        };
        let commands = self.follow(session, endpoint, after_seq);
        let _ = commands.send(command);
        followed.insert(session.to_owned(), commands);
    }

    /// Takes up a conversation whose turn was running, without sending anything.
    pub(crate) fn watch(&self, session: &str, endpoint: &Arc<Endpoint>, after_seq: u64) {
        lock(&self.followed)
            .entry(session.to_owned())
            .or_insert_with(|| self.follow(session, endpoint, after_seq));
    }

    fn follow(
        &self,
        session: &str,
        endpoint: &Arc<Endpoint>,
        after_seq: u64,
    ) -> mpsc::Sender<ChatCommand> {
        let (sender, commands) = mpsc::channel();
        let follower = Follower {
            session: session.to_owned(),
            endpoint: Arc::clone(endpoint),
            deliver: Arc::clone(&self.deliver),
            commands,
            pending: VecDeque::new(),
            seq: after_seq,
        };
        thread::spawn(move || follower.run());
        sender
    }
}

struct Follower {
    session: String,
    endpoint: Arc<Endpoint>,
    deliver: Deliver,
    commands: mpsc::Receiver<ChatCommand>,
    /// Sent or not, until the host says it has them.
    pending: VecDeque<ChatCommand>,
    seq: u64,
}

enum Ended {
    Lost,
    Done,
}

impl Follower {
    fn run(mut self) {
        while !self.endpoint.is_closed() {
            if matches!(self.connected(), Ended::Done) {
                return;
            }
            thread::sleep(OFFLINE_WAIT);
        }
    }

    /// One connection's worth of following.
    fn connected(&mut self) -> Ended {
        let Ok(connection) = self.endpoint.connection(false) else {
            return Ended::Lost;
        };
        let (events, incoming) = mpsc::sync_channel(STREAM_WINDOW);
        let Ok(channel) = connection.register_stream(events) else {
            return Ended::Lost;
        };
        let send = |command: &ChatCommand| {
            connection.send_on_wait(channel, || Message::ChatCommand(Box::new(command.clone())))
        };
        let attached = connection
            .send_on_wait(channel, || Message::ChatAttach {
                session: self.session.clone(),
                after_seq: self.seq,
            })
            .and_then(|()| self.pending.iter().try_for_each(send));
        let ended = if attached.is_err() {
            Ended::Lost
        } else {
            loop {
                while let Ok(command) = self.commands.try_recv() {
                    // A lost send is repeated by the next connection.
                    let _ = send(&command);
                    self.pending.push_back(command);
                }
                match incoming.recv_timeout(POLL) {
                    Ok(ServerEvent::Chat { record }) => {
                        let _ = connection.send_on_wait(channel, || Message::StreamCredit);
                        if self.take(*record) {
                            break Ended::Done;
                        }
                    }
                    // The host's process is gone. A new command starts another.
                    Ok(ServerEvent::ChatUnavailable { message }) => {
                        if !self.pending.is_empty() {
                            (self.deliver)(&self.session, failure(self.seq, message));
                        }
                        // Given up on: they must not run by themselves at the next launch.
                        for command in self.pending.drain(..) {
                            let dropped = ChatRecord {
                                accepted: Some(command.id),
                                ..ChatRecord::default()
                            };
                            (self.deliver)(&self.session, dropped);
                        }
                        break Ended::Done;
                    }
                    Ok(_) => {}
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break Ended::Lost,
                }
            }
        };
        connection.close_stream(channel);
        ended
    }

    /// Returns true once the conversation was closed on the host.
    fn take(&mut self, record: ChatRecord) -> bool {
        if record.seq <= self.seq {
            return false;
        }
        self.seq = record.seq;
        let mut closed = false;
        if let Some(id) = record.accepted {
            closed = self
                .pending
                .iter()
                .any(|command| command.id == id && matches!(command.action, ChatAction::Close));
            self.pending.retain(|command| command.id != id);
        }
        (self.deliver)(&self.session, record);
        if closed {
            // The log went with the host's folder: a conversation taken up again numbers from 1.
            let reset = ChatRecord {
                ended: true,
                ..ChatRecord::default()
            };
            (self.deliver)(&self.session, reset);
        }
        closed
    }
}

fn failure(seq: u64, message: String) -> ChatRecord {
    ChatRecord {
        seq,
        event: Some(lynx_core::chat::ChatEvent::Failed { message }),
        ..ChatRecord::default()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
