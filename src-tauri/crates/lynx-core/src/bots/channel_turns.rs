//! A channel in the chat core. Its conversation is `channel:<id>`; each member speaks through a
//! session of its own, `bot:<bot>:ch-<id>`, whose events are shown in the channel.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use sha2::{Digest as _, Sha256};

use super::bot_folder::BotError;
use super::channel_chat::{
    Author, Briefing, ChannelChat, ChannelLine, ChannelSink, ClaudeAnswer, MAX_MESSAGE,
};
use crate::chat::chat_dispatch::ChatDispatch;
use crate::chat::chat_queue::Outgoing;
use crate::chat::chat_sessions::{ChatAgent, ChatChoice};
use crate::chat::conversation_key::{ConversationKey, SessionKey, channel_label};
use crate::chat::{ChatError, ChatEvent, ChatMode, Prompt};
use crate::storage::DatabaseError;

/// The id of a channel, from the id of its conversation in the chat.
pub fn channel_of(conversation: &str) -> Option<&str> {
    conversation.strip_prefix("channel:")
}

pub fn conversation_of(channel: &str) -> String {
    ConversationKey::Channel {
        id: channel.to_owned(),
    }
    .to_string()
}

/// The turn a channel is waiting for a member to finish.
struct Waiting {
    said: String,
    done: Sender<ClaudeAnswer>,
}

#[derive(Default)]
struct Runs {
    waiting: HashMap<String, Waiting>,
    /// The session of the member that spoke last in each channel, which is the one Stop reaches.
    speaking: HashMap<String, String>,
    /// Members in a turn their agent began by itself, as when a background task of theirs ends.
    own: HashMap<String, OwnTurn>,
    /// Channels whose members are taking their turns.
    rounds: HashSet<String>,
    /// What members asked and the person has not answered, by the number the screen knows it by.
    asks: HashMap<u32, Ask>,
    last_ask: u32,
}

struct OwnTurn {
    channel: String,
    /// Begun with the channel quiet. One begun during a round only shows what it asks.
    shown: bool,
}

struct Ask {
    channel: String,
    session: String,
    /// The number in the member's session: each session counts from one.
    real: u32,
    event: ChatEvent,
}

impl Runs {
    /// Gives a permission or question a number of its own, so the answer finds who asked.
    fn number(&mut self, channel: &str, session: &str, mut event: ChatEvent) -> ChatEvent {
        let (ChatEvent::Permission { id, .. } | ChatEvent::Question { id, .. }) = &mut event else {
            return event;
        };
        self.last_ask += 1;
        let real = std::mem::replace(id, self.last_ask);
        let ask = Ask {
            channel: channel.to_owned(),
            session: session.to_owned(),
            real,
            event: event.clone(),
        };
        self.asks.insert(self.last_ask, ask);
        event
    }

    /// Whether the channel is quiet but for members' own turns, and none of those is shown.
    fn quiet(&self, channel: &str) -> bool {
        !self.rounds.contains(channel)
            && !self
                .own
                .values()
                .any(|own| own.shown && own.channel == channel)
    }
}

/// What to do with something a member's agent said.
enum Heard {
    Show(ChatEvent),
    Drop,
    /// A turn of its own begins: show it, then name the speaker.
    Begin(ChatEvent),
}

/// The member turns that are running, for the events of their sessions.
#[derive(Default)]
pub struct ChannelRuns {
    runs: Mutex<Runs>,
    /// A member's own turn ended.
    ended: Condvar,
}

impl ChannelRuns {
    pub fn speaker(&self, channel: &str) -> Option<String> {
        self.lock().speaking.get(channel).cloned()
    }

    /// Whether anyone is writing in the channel, or waiting to.
    pub fn writing(&self, channel: &str) -> bool {
        let runs = self.lock();
        runs.rounds.contains(channel) || runs.own.values().any(|own| own.channel == channel)
    }

    fn round(&self, channel: &str, running: bool) {
        let mut runs = self.lock();
        if running {
            runs.rounds.insert(channel.to_owned());
        } else {
            runs.rounds.remove(channel);
        }
    }

    /// What still waits for the person in a channel. The screen drops it when a turn ends there.
    fn pending(&self, channel: &str) -> Vec<ChatEvent> {
        let runs = self.lock();
        let mut asks: Vec<_> = runs
            .asks
            .iter()
            .filter(|(_, ask)| ask.channel == channel)
            .collect();
        asks.sort_by_key(|(number, _)| **number);
        asks.into_iter().map(|(_, ask)| ask.event.clone()).collect()
    }

    /// Who asked what the screen knows as `number`, and by which number it asked.
    pub fn take_ask(&self, channel: &str, number: u32) -> Option<(String, u32)> {
        let mut runs = self.lock();
        if runs.asks.get(&number)?.channel != channel {
            return None;
        }
        runs.asks.remove(&number).map(|ask| (ask.session, ask.real))
    }

    /// Waits out a turn the member began by itself, so its end is not taken for an answer.
    fn wait_own(&self, session: &str) {
        let runs = self.lock();
        drop(
            self.ended
                .wait_while(runs, |runs| runs.own.contains_key(session))
                .unwrap_or_else(PoisonError::into_inner),
        );
    }

    /// Ends the wait for a session that is going away. Returns the channel its own turn leaves quiet.
    pub fn forget(&self, session: &str) -> Option<String> {
        let mut runs = self.lock();
        runs.waiting.remove(session);
        runs.speaking.retain(|_, speaking| speaking != session);
        runs.asks.retain(|_, ask| ask.session != session);
        let own = runs.own.remove(session)?;
        self.ended.notify_all();
        (own.shown && runs.quiet(&own.channel)).then_some(own.channel)
    }

    fn hear(&self, channel: &str, session: &str, event: ChatEvent) -> Heard {
        let mut runs = self.lock();
        let ends = matches!(
            event,
            ChatEvent::TurnEnded { .. } | ChatEvent::Failed { .. } | ChatEvent::Closed
        );
        let asks = matches!(
            event,
            ChatEvent::Permission { .. } | ChatEvent::Question { .. }
        );
        if ends {
            runs.asks.retain(|_, ask| ask.session != session);
        }
        if let Some(shown) = runs.own.get(session).map(|own| own.shown) {
            if ends {
                runs.own.remove(session);
                self.ended.notify_all();
                return if shown && runs.quiet(channel) {
                    Heard::Show(event)
                } else {
                    Heard::Drop
                };
            }
            // shortcut: what a member says by itself while another one is writing is not shown.
            return if shown || asks {
                Heard::Show(runs.number(channel, session, event))
            } else {
                Heard::Drop
            };
        }
        if let Some(waiting) = runs.waiting.get_mut(session) {
            let answer = match &event {
                ChatEvent::Message { text } => {
                    waiting.said.push_str(text);
                    return Heard::Show(event);
                }
                ChatEvent::TurnEnded { stop_reason } => ClaudeAnswer {
                    ok: true,
                    text: std::mem::take(&mut waiting.said),
                    stopped: stop_reason == "cancelled",
                },
                ChatEvent::Failed { message } => failure(message.clone()),
                ChatEvent::Closed => failure("the agent closed".to_owned()),
                ChatEvent::TurnStarted => return Heard::Drop,
                _ => return Heard::Show(runs.number(channel, session, event)),
            };
            if let Some(waiting) = runs.waiting.remove(session) {
                let _ = waiting.done.send(answer);
            }
            return Heard::Drop;
        }
        if event == ChatEvent::TurnStarted {
            let shown = !runs.rounds.contains(channel);
            let own = OwnTurn {
                channel: channel.to_owned(),
                shown,
            };
            runs.own.insert(session.to_owned(), own);
            if !shown {
                return Heard::Drop;
            }
            runs.speaking.insert(channel.to_owned(), session.to_owned());
            return Heard::Begin(event);
        }
        // A question is never lost: its member waits until it is answered.
        if asks {
            return Heard::Show(runs.number(channel, session, event));
        }
        Heard::Drop
    }

    fn lock(&self) -> MutexGuard<'_, Runs> {
        self.runs.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn failure(text: String) -> ClaudeAnswer {
    ClaudeAnswer {
        ok: false,
        text,
        stopped: false,
    }
}

/// Members that run on another machine, `<bot>@<host>`. What their agent says there comes back
/// through `ChannelDesk::relay`.
pub trait RemoteMembers: Send + Sync {
    /// Starts the member's turn on its machine.
    fn send(
        &self,
        channel: &str,
        bot: &str,
        briefing: &Briefing,
        mode: Option<ChatMode>,
    ) -> Result<(), String>;
    /// Stops the turn of a member's session.
    fn cancel(&self, session: &SessionKey);
}

/// The channels of one machine: who is speaking, and the chat loop that carries it. The desktop and
/// a host's daemon each have one.
#[derive(Clone)]
pub struct ChannelDesk {
    pub chat: Arc<ChannelChat>,
    pub runs: Arc<ChannelRuns>,
    pub dispatch: ChatDispatch,
    /// How the members of other machines are reached; a host's daemon has none.
    pub remote: Option<Arc<dyn RemoteMembers>>,
}

impl ChannelDesk {
    /// What a member's session says goes to its channel.
    pub fn relay(&self, key: &SessionKey, event: ChatEvent) {
        let SessionKey::Channel { bot, id } = key else {
            return;
        };
        let session = key.to_string();
        if matches!(event, ChatEvent::TurnEnded { .. })
            && let Some(agent) = self.dispatch.sessions.agent_session(&session)
            && let Err(error) = self.dispatch.history.keep_agent_session(&session, &agent)
        {
            log::error!("could not save the agent's session: {error}");
        }
        let room = conversation_of(id);
        match self.runs.hear(id, &session, event) {
            Heard::Drop => {}
            Heard::Show(event) => self.show(id, event),
            Heard::Begin(event) => {
                self.dispatch.relay(&room, event);
                self.dispatch
                    .relay(&room, ChatEvent::Speaker { bot: bot.clone() });
            }
        }
    }

    /// Says it in the channel. A turn that ends there takes the cards off the screen, so what another
    /// member still asks is shown again.
    fn show(&self, id: &str, event: ChatEvent) {
        let room = conversation_of(id);
        let ends = matches!(
            event,
            ChatEvent::TurnEnded { .. } | ChatEvent::Failed { .. } | ChatEvent::Closed
        );
        self.dispatch.relay(&room, event);
        if ends {
            for ask in self.runs.pending(id) {
                self.dispatch.relay(&room, ask);
            }
        }
    }

    /// Queues what woke a member of a channel, to be answered there. False when the channel is gone
    /// or the bot left it, so the note has to go somewhere else.
    pub fn report(&self, bot: &str, id: &str, note: &str) -> Result<bool, DatabaseError> {
        let Ok((dir, settings)) = self.chat.folder(id) else {
            return Ok(false);
        };
        if !settings.members.iter().any(|member| member == bot) {
            return Ok(false);
        }
        let message = Outgoing {
            worktree: dir.display().to_string(),
            agent: ChatAgent::Claude,
            choice: ChatChoice {
                mode: Some(ChatMode::All),
                ..ChatChoice::default()
            },
            text: note.to_owned(),
            images: Vec::new(),
            to: Some(bot.to_owned()),
            origin: None,
        };
        self.dispatch.enqueue(&conversation_of(id), &message)?;
        Ok(true)
    }

    /// Answers one queued message of a channel, off the caller's thread: the members take their
    /// turns. A private message between two bots ends in `answered`, with who it was for, who wrote
    /// it and what came back.
    pub fn run(
        &self,
        id: &str,
        message: Outgoing,
        answered: impl FnOnce(&str, &SessionKey, Option<&ClaudeAnswer>) + Send + 'static,
    ) {
        let (desk, id) = (self.clone(), id.to_owned());
        // Marked before the thread starts, so nothing a member does on its own ends this turn.
        self.runs.round(&id, true);
        std::thread::spawn(move || {
            let conversation = conversation_of(&id);
            let mode = message.choice.mode;
            // A private message between two bots: the pair's conversation shows it as its author's,
            // and the other one answers.
            let private = message
                .to
                .as_deref()
                .zip(message.origin.as_deref())
                .and_then(|(to, origin)| Some((to.to_owned(), origin.parse::<SessionKey>().ok()?)));
            if let Some((_, origin)) = &private {
                let speaker = ChatEvent::Speaker {
                    bot: origin.bot().to_owned(),
                };
                desk.dispatch.relay(&conversation, speaker);
                let text = message.text.clone();
                desk.dispatch
                    .relay(&conversation, ChatEvent::Message { text });
                // The member reads the conversation from the history.
                if let Err(error) = desk.dispatch.history.flush(&conversation) {
                    log::error!("could not save a private message: {error}");
                }
            }
            let mut room = Room {
                desk: &desk,
                conversation: conversation.clone(),
            };
            let note = match &private {
                Some(_) => {
                    "A última mensagem acima, de outro membro, é uma mensagem privada para você. Responda agora: o que você escrever volta para ele. Não use bot_message nesta conversa."
                }
                None => message.text.as_str(),
            };
            let report = message.to.as_deref().map(|bot| (bot, note));
            let mut said = None;
            let outcome = if message.text.chars().count() > MAX_MESSAGE && report.is_none() {
                Err(BotError::InvalidMessage)
            } else {
                desk.chat
                    .answer(&id, report, &mut room, |bot, briefing, _| {
                        let answer = desk.speak(&id, bot, briefing, mode);
                        said = Some(answer.clone());
                        answer
                    })
            };
            let event = match outcome {
                Ok(stopped) => ChatEvent::TurnEnded {
                    stop_reason: if stopped { "cancelled" } else { "end_turn" }.to_owned(),
                },
                Err(error) => ChatEvent::Failed {
                    message: error.to_string(),
                },
            };
            desk.runs.round(&id, false);
            desk.show(&id, event);
            if let Some((to, origin)) = private {
                answered(&to, &origin, said.as_ref());
            }
        });
    }

    /// One member's turn: it is named in the channel, and what it writes shows there as it comes.
    fn speak(
        &self,
        id: &str,
        bot: &str,
        briefing: &Briefing,
        mode: Option<ChatMode>,
    ) -> ClaudeAnswer {
        let room = conversation_of(id);
        let speaker = ChatEvent::Speaker {
            bot: bot.to_owned(),
        };
        self.dispatch.relay(&room, speaker);
        let session = SessionKey::Channel {
            bot: bot.to_owned(),
            id: id.to_owned(),
        }
        .to_string();
        let runs = &self.runs;
        let (done, answer) = mpsc::channel();
        // Named first, so Stop reaches a turn of its own that is being waited out.
        runs.lock().speaking.insert(id.to_owned(), session.clone());
        runs.wait_own(&session);
        if self.chat.stopped(id) {
            return ClaudeAnswer {
                ok: true,
                text: String::new(),
                stopped: true,
            };
        }
        runs.lock().waiting.insert(
            session.clone(),
            Waiting {
                said: String::new(),
                done,
            },
        );
        let sent = match &self.remote {
            Some(remote) if bot.contains('@') => {
                let sent = remote.send(id, bot, briefing, mode);
                // Stopped while the machine was still being reached.
                if sent.is_ok() && self.chat.stopped(id) {
                    remote.cancel(&SessionKey::of(bot, &channel_label(id)));
                }
                sent
            }
            _ => self.send(id, &session, briefing, mode),
        };
        if let Err(error) = sent {
            runs.forget(&session);
            return failure(error);
        }
        // The sender goes away when the session is removed, as when the bot is deleted.
        answer.recv().unwrap_or_else(|_| ClaudeAnswer {
            ok: true,
            text: String::new(),
            stopped: true,
        })
    }

    /// Sends a member its turn: only what is new when its agent takes up its own conversation, and
    /// all of it when the conversation starts now.
    pub fn send(
        &self,
        id: &str,
        session: &str,
        briefing: &Briefing,
        mode: Option<ChatMode>,
    ) -> Result<(), String> {
        let history = &self.dispatch.history;
        let sessions = &self.dispatch.sessions;
        let profile = || {
            sessions
                .profile_of(session)
                .unwrap_or_else(|| Err("this bot conversation is not run here".to_owned()))
        };
        let first = profile()?;
        let text = |error: DatabaseError| error.to_string();
        history
            .database()
            .ensure_chat(session, &first.worktree)
            .map_err(text)?;
        let context = format!("{:x}", Sha256::digest(first.context.as_bytes()));
        let changed = history
            .database()
            .change_chat_context(session, &context)
            .map_err(text)?;
        let resume = history
            .agent_session(session)
            .map_err(text)?
            .filter(|_| !changed);
        let choice = ChatChoice {
            mode,
            ..ChatChoice::default()
        };
        let turn = |resume: Option<&str>, profile, words: &str| {
            sessions.send_with(
                session,
                profile,
                choice.clone(),
                resume,
                Prompt::from(words.to_owned()),
            )
        };
        let words = if resume.is_some() {
            &briefing.fresh
        } else {
            &briefing.whole
        };
        let sent = match turn(resume.as_deref(), first, words) {
            // The agent no longer has that conversation.
            Err(_) if resume.is_some() => turn(None, profile()?, &briefing.whole),
            sent => sent,
        };
        sent.map_err(|error| error.to_string())?;
        // Stopped while the agent was still starting.
        if self.chat.stopped(id) {
            sessions
                .cancel(session)
                .map_err(|error| error.to_string())?;
        }
        if let Some(agent) = sessions.agent_session(session) {
            history.keep_agent_session(session, &agent).map_err(text)?;
        }
        Ok(())
    }

    /// The person stops a channel: who is writing, and who was waiting.
    pub fn stop(&self, id: &str) -> Result<(), ChatError> {
        self.chat.stop(id);
        let Some(session) = self.runs.speaker(id) else {
            return Ok(());
        };
        if let Some(remote) = &self.remote
            && let Ok(key) = session.parse::<SessionKey>()
            && key.bot().contains('@')
        {
            remote.cancel(&key);
            return Ok(());
        }
        self.dispatch.sessions.cancel(&session)
    }

    /// Forgets a member's session and what was waiting for it; the caller ends the session itself.
    pub fn drop_session(&self, session: &str) {
        let quiet = self.runs.forget(session);
        self.dispatch.queue.forget(session);
        if let Some(id) = quiet {
            let ended = ChatEvent::TurnEnded {
                stop_reason: "cancelled".to_owned(),
            };
            self.show(&id, ended);
        }
    }
}

/// The channel's conversation as the chat keeps it.
struct Room<'a> {
    desk: &'a ChannelDesk,
    conversation: String,
}

impl ChannelSink for Room<'_> {
    fn history(&mut self) -> Result<Vec<ChannelLine>, BotError> {
        let said = self
            .desk
            .dispatch
            .history
            .database()
            .channel_said(&self.conversation)
            .map_err(|error| BotError::Io(std::io::Error::other(error.to_string())))?;
        Ok(said
            .into_iter()
            .map(|(speaker, text)| match speaker {
                Some(bot) => ChannelLine::new(Author::Bot, &text).spoken_by(&bot),
                None => ChannelLine::new(Author::User, &text),
            })
            .collect())
    }

    fn problem(&mut self, text: &str) {
        let event = ChatEvent::Error {
            text: text.to_owned(),
        };
        self.desk.dispatch.relay(&self.conversation, event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_members_turn_ends_with_what_it_wrote_and_the_channel_stays_open() {
        let runs = ChannelRuns::default();
        let (done, answer) = mpsc::channel();
        runs.lock().waiting.insert(
            "bot:ada:ch-dev".to_owned(),
            Waiting {
                said: String::new(),
                done,
            },
        );
        let hear = |session: &str, event: ChatEvent| runs.hear("dev", session, event);
        runs.round("dev", true);
        assert!(matches!(
            hear(
                "bot:ada:ch-dev",
                ChatEvent::Message {
                    text: "hi".to_owned()
                }
            ),
            Heard::Show(_)
        ));
        assert!(matches!(hear("bot:ada:ch-dev", ended()), Heard::Drop));
        assert_eq!(answer.recv().expect("answer").text, "hi");
    }

    fn ended() -> ChatEvent {
        ChatEvent::TurnEnded {
            stop_reason: "end_turn".to_owned(),
        }
    }

    fn asked(id: u32) -> ChatEvent {
        ChatEvent::Question {
            id,
            questions: Vec::new(),
        }
    }

    #[test]
    fn a_turn_of_its_own_never_ends_the_channel_in_the_middle_of_a_round() {
        let runs = ChannelRuns::default();
        let hear = |session: &str, event: ChatEvent| runs.hear("dev", session, event);
        // Between two members of a round, when nobody is being waited for.
        runs.round("dev", true);
        assert!(matches!(
            hear("bot:bento:ch-dev", ChatEvent::TurnStarted),
            Heard::Drop
        ));
        assert!(matches!(hear("bot:bento:ch-dev", ended()), Heard::Drop));
        // Begun while quiet, ending after a round took the channel.
        runs.round("dev", false);
        assert!(matches!(
            hear("bot:bento:ch-dev", ChatEvent::TurnStarted),
            Heard::Begin(_)
        ));
        runs.round("dev", true);
        assert!(matches!(hear("bot:bento:ch-dev", ended()), Heard::Drop));
        // Two at once: only the last one ends it.
        runs.round("dev", false);
        for bot in ["bot:ada:ch-dev", "bot:bento:ch-dev"] {
            assert!(matches!(hear(bot, ChatEvent::TurnStarted), Heard::Begin(_)));
        }
        assert!(runs.writing("dev"));
        assert!(matches!(hear("bot:ada:ch-dev", ended()), Heard::Drop));
        assert!(matches!(hear("bot:bento:ch-dev", ended()), Heard::Show(_)));
        assert!(!runs.writing("dev"));
    }

    #[test]
    fn what_a_turn_of_its_own_asks_while_another_writes_is_shown_and_answered_to_it() {
        let runs = ChannelRuns::default();
        let hear = |session: &str, event: ChatEvent| runs.hear("dev", session, event);
        let (done, _answer) = mpsc::channel();
        runs.round("dev", true);
        runs.lock().waiting.insert(
            "bot:ada:ch-dev".to_owned(),
            Waiting {
                said: String::new(),
                done,
            },
        );
        hear("bot:bento:ch-dev", ChatEvent::TurnStarted);
        // Each session counts from one, so both ask with the same number.
        for (session, number) in [("bot:ada:ch-dev", 1), ("bot:bento:ch-dev", 2)] {
            let Heard::Show(event) = hear(session, asked(1)) else {
                panic!("the question of {session} is shown");
            };
            assert_eq!(event, asked(number));
        }
        // The round ends; what bento asked is still there to be shown again.
        hear("bot:ada:ch-dev", ended());
        runs.round("dev", false);
        assert_eq!(runs.pending("dev"), [asked(2)]);
        assert_eq!(runs.take_ask("other", 2), None);
        assert_eq!(
            runs.take_ask("dev", 2),
            Some(("bot:bento:ch-dev".to_owned(), 1))
        );
        // Its turn is waited out before it is given another.
        std::thread::scope(|scope| {
            let waited = scope.spawn(|| runs.wait_own("bot:bento:ch-dev"));
            assert!(matches!(hear("bot:bento:ch-dev", ended()), Heard::Drop));
            waited.join().expect("waited");
        });
    }
}
