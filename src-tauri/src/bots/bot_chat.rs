//! Talks to a bot: keeps its conversation in the bot's folder and asks its engine for each reply.
//! The conversation file is read and written under a lock, so two messages cannot overwrite each
//! other. The lock is never held while the engine answers; a bot that is answering is marked busy,
//! so it cannot be deleted under the answer.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use chrono::Local;
use serde::{Deserialize, Serialize};
use specta::Type;
use uuid::Uuid;

use super::bot_access::{AccessRequest, AccessState, Grant, RegisteredRepos};
use super::bot_activity::{self, ActivityNotify, ActivitySnapshot, TurnTrace};
use super::bot_configuration::ConfigurationChange;
use super::bot_conversation::{self, Author, ChatMessage, MAX_MESSAGE};
use super::bot_folder::{self, BotError, BotFolder, BotSettings};
use super::bot_image::{self, ChatImage, PreparedImage, TurnImage};
use super::bot_memory;
use super::bot_memory_capture;
use super::bot_recall;
use super::bot_thread::{self, ThreadSummary};
use super::bot_tools::Announce;
use super::bot_topics;
use super::bot_turn::{self, TurnRecord, TurnState};
use super::claude_cli::{ClaudeAnswer, ClaudeCli};
use super::command_permissions;
use super::confidential_ledger::{self, Ledger, TurnPlan, narrow};
use super::conversation_key::SessionKey;
use super::turn_note;
use crate::orchestration::reports::{ReportSource, Reports};

/// What asking for access did: the person is asked now, or was asked and has not answered yet.
pub enum RequestOutcome {
    /// The message that asks, and the thread it was written in.
    Asked(Box<ChatMessage>, String),
    AlreadyAsked,
}

/// The bot's answer, or the reason there is none. `ok` says which.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BotReply {
    pub ok: bool,
    pub text: String,
}

/// Told the key of a thread whose turns changed.
type TurnsChanged = Arc<dyn Fn(&str) + Send + Sync>;

/// Shows a piece of a reply that no request is there to stream: the key of its thread, the bot writing it, and the piece.
type StreamSink = Arc<dyn Fn(&str, &str, &str) + Send + Sync>;

pub struct BotChat {
    bots_dir: PathBuf,
    claude: Arc<dyn Engine>,
    file: Mutex<()>,
    /// The threads whose reply is being written right now, as `<bot>:<thread>`. A bot answers in several
    /// threads at once, each on its own.
    busy: Mutex<HashSet<String>>,
    /// What a claimed thread is doing, keyed as `busy` is. Present exactly while the thread is claimed.
    runs: Mutex<HashMap<String, Run>>,
    /// Told the key of a thread whose turns changed, so the screen reads them again. Attached by the app.
    turns_changed: OnceLock<TurnsChanged>,
    /// Set when the chat core runs the bots' threads: what wakes a bot goes to its queue.
    core: OnceLock<CoreDelivery>,
    core_images: OnceLock<CoreImages>,
    core_said: OnceLock<CoreSaid>,
    core_busy: OnceLock<CoreBusy>,
    /// Set when a bot sees every registered project, with no grant to ask for.
    all_projects: OnceLock<Arc<dyn RegisteredRepos>>,
    /// Shows the pieces of the replies a wake writes, since no request streams them.
    stream: OnceLock<StreamSink>,
    activity: OnceLock<ActivityNotify>,
    /// What each thread of a bot must hear about its runs, in order, until it has time to look. The key
    /// is `<bot>:<label>`, the label being the thread, or the channel a run came from.
    wakes: Mutex<HashMap<SessionKey, VecDeque<Wake>>>,
    /// Where the reports of a bot's runs are read from, when its turn comes. Attached once the orchestration exists.
    reports: OnceLock<Arc<dyn ReportSource>>,
    /// Shows a reply a bot wrote on its own, such as one answering a run's news.
    announce: OnceLock<Announce>,
    /// What each thread has said since its memory was last filed, keyed `<bot>:<thread>`.
    captures: Mutex<HashMap<String, Captured>>,
    /// Memory capture asks the CLI one thing at a time.
    capturing: Mutex<()>,
    /// Whether to file what a conversation says without the bot asking. Off until the app attaches it.
    capture_on: OnceLock<Arc<dyn Fn() -> bool + Send + Sync>>,
}

/// How many turns of a thread go by before what it said is filed into the bot's memory.
const CAPTURE_TURNS: u32 = 4;

#[derive(Default)]
struct Captured {
    turns: u32,
    /// How many messages of the thread were already read.
    upto: usize,
}

/// What writes a bot's answers: the Claude CLI in the app, and a fake in the tests.
pub trait Engine: Send + Sync {
    fn ask_streaming(
        &self,
        session: &SessionKey,
        message: &str,
        on_text: &mut dyn FnMut(&str),
    ) -> ClaudeAnswer;
    fn ask_in(&self, dir: &Path, instructions: &str, message: &str) -> ClaudeAnswer;
    fn stop(&self, session: &SessionKey) -> bool;

    /// The plan a bot's next turn runs with. An engine that does not say is sealed: protected, with no source.
    fn plan_of(&self, _bot: &str) -> TurnPlan {
        TurnPlan::sealed()
    }

    /// Explicit pixels for this turn only, never relayed as text or silently dropped.
    fn ask_image(
        &self,
        _session: &SessionKey,
        _message: &str,
        _plan: &TurnPlan,
        _image: &TurnImage,
        _on_text: &mut dyn FnMut(&str),
    ) -> ClaudeAnswer {
        image_error("This engine cannot receive images.")
    }

    /// Runs a turn under `plan`. An engine that cannot keep a protected turn apart refuses it, and never runs it.
    fn ask_planned(
        &self,
        session: &SessionKey,
        message: &str,
        plan: &TurnPlan,
        on_text: &mut dyn FnMut(&str),
    ) -> ClaudeAnswer {
        if plan.confidential {
            return ClaudeAnswer {
                ok: false,
                text: "This private turn cannot be restarted. Start a new chat to continue."
                    .to_owned(),
                stopped: false,
            };
        }
        self.ask_streaming(session, message, on_text)
    }
}

impl Engine for ClaudeCli {
    fn ask_streaming(
        &self,
        session: &SessionKey,
        message: &str,
        on_text: &mut dyn FnMut(&str),
    ) -> ClaudeAnswer {
        ClaudeCli::ask_streaming(self, session, message, on_text)
    }

    fn plan_of(&self, _bot: &str) -> TurnPlan {
        TurnPlan::open()
    }

    fn ask_planned(
        &self,
        session: &SessionKey,
        message: &str,
        plan: &TurnPlan,
        on_text: &mut dyn FnMut(&str),
    ) -> ClaudeAnswer {
        ClaudeCli::ask_planned(self, session, message, plan, on_text)
    }

    fn ask_image(
        &self,
        session: &SessionKey,
        message: &str,
        plan: &TurnPlan,
        image: &TurnImage,
        on_text: &mut dyn FnMut(&str),
    ) -> ClaudeAnswer {
        ClaudeCli::ask_image(self, session, message, plan, image, on_text)
    }

    fn ask_in(&self, dir: &Path, instructions: &str, message: &str) -> ClaudeAnswer {
        ClaudeCli::ask_in(self, dir, instructions, message)
    }

    fn stop(&self, session: &SessionKey) -> bool {
        ClaudeCli::stop(self, session)
    }
}

/// Marks a bot, or a channel, as answering for as long as it is held.
pub(super) struct Turn<'a> {
    pub(super) busy: &'a Mutex<HashSet<String>>,
    pub(super) id: String,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        lock(self.busy).remove(&self.id);
    }
}

impl BotChat {
    pub fn new<E: Engine + 'static>(bots_dir: PathBuf, claude: Arc<E>) -> Self {
        Self {
            bots_dir,
            claude,
            file: Mutex::new(()),
            busy: Mutex::new(HashSet::new()),
            runs: Mutex::new(HashMap::new()),
            turns_changed: OnceLock::new(),
            all_projects: OnceLock::new(),
            core: OnceLock::new(),
            core_images: OnceLock::new(),
            core_said: OnceLock::new(),
            core_busy: OnceLock::new(),
            stream: OnceLock::new(),
            activity: OnceLock::new(),
            wakes: Mutex::new(HashMap::new()),
            reports: OnceLock::new(),
            announce: OnceLock::new(),
            captures: Mutex::new(HashMap::new()),
            capturing: Mutex::new(()),
            capture_on: OnceLock::new(),
        }
    }

    /// Connects the setting that turns memory capture on or off.
    pub fn attach_capture(&self, on: Arc<dyn Fn() -> bool + Send + Sync>) {
        let _ = self.capture_on.set(on);
    }

    /// Counts a finished turn of a thread and, every few turns, files what it said into the bot's
    /// memory on a thread of its own.
    pub fn after_turn(chat: Arc<BotChat>, bot: String, thread: String) {
        // What came from outside never becomes a memory the live conversation reads.
        if !super::conversation_key::trigger_thread_id(&thread)
            && chat.capture_on.get().is_some_and(|on| on())
            && chat.count_turn(&bot, &thread)
        {
            std::thread::spawn(move || chat.file_memory(&bot, &thread));
        }
    }

    /// Counts one turn of a thread. True when it was the one that makes it time to file.
    fn count_turn(&self, bot: &str, thread: &str) -> bool {
        let mut captures = lock(&self.captures);
        let state = captures.entry(turn_key(bot, thread)).or_default();
        state.turns += 1;
        state.turns >= CAPTURE_TURNS
    }

    /// Files what a thread said since the last time, if it is worth asking the CLI about.
    fn file_memory(&self, bot: &str, thread: &str) {
        let key = turn_key(bot, thread);
        let upto = {
            let mut captures = lock(&self.captures);
            let Some(state) = captures.get_mut(&key) else {
                return;
            };
            state.turns = 0;
            state.upto
        };
        if let Some(read) = self.capture(bot, thread, upto)
            && let Some(state) = lock(&self.captures).get_mut(&key)
        {
            state.upto = read;
        }
    }

    /// Asks the CLI what is new in the thread's messages from `upto` on and files it. Returns how many
    /// messages were read, or None when the thread was answering or the CLI did not answer, so the
    /// same messages are read again next time.
    fn capture(&self, bot: &str, thread: &str, upto: usize) -> Option<usize> {
        if lock(&self.busy).contains(&turn_key(bot, thread)) {
            return None;
        }
        let folder = BotFolder::existing(&self.bots_dir, bot).ok()?;
        let dir = bot_thread::dir(folder.dir(), thread).ok()?;
        let core = self
            .core_said
            .get()
            .filter(|_| self.in_core(&SessionKey::thread(bot, thread)));
        // The position counts every message; the marks then leave the protected ones out of what is read.
        let (read, fresh): (usize, Vec<ChatMessage>) = if let Some(said) = core {
            let said = said(&bot_thread::key_of(bot, thread))?;
            let fresh = said
                .get(upto.min(said.len())..)?
                .iter()
                .map(|(kind, text)| {
                    let author = match kind.as_str() {
                        "user" => Author::User,
                        _ => Author::Bot,
                    };
                    ChatMessage::new(author, text)
                })
                .collect();
            (said.len(), fresh)
        } else {
            let (history, ledger) = {
                let _guard = self.lock();
                (
                    bot_conversation::read(&dir).ok()?,
                    confidential_ledger::read(&dir).ok()?,
                )
            };
            let fresh = history
                .get(upto.min(history.len())..)?
                .iter()
                .filter(|message| !ledger.is_marked(&message.id))
                .cloned()
                .collect();
            (history.len(), fresh)
        };
        if !fresh.iter().any(|turn| turn.author == Author::User) {
            return Some(read);
        }
        let name = folder.settings().ok()?.name;
        let turns = bot_conversation::lines(&fresh, &|turn| match turn.author {
            Author::User => "Pessoa".to_owned(),
            _ => name.clone(),
        });
        let _one = lock(&self.capturing);
        let question = bot_memory_capture::prompt(
            &bot_memory::read(folder.dir()),
            &bot_topics::list(folder.dir()),
            &turns,
        );
        let answer = self
            .claude
            .ask_in(folder.dir(), bot_memory_capture::INSTRUCTIONS, &question);
        if !answer.ok {
            return None;
        }
        let today = Local::now().format("%Y-%m-%d").to_string();
        let filed = bot_memory_capture::apply(
            folder.dir(),
            &bot_memory_capture::parse(&answer.text),
            &today,
        );
        log::info!("memory capture: {bot} filed {filed} note(s)");
        Some(read)
    }

    /// Connects the chat to the chat screen, which shows the replies a bot writes on its own.
    pub fn attach_announce(&self, announce: Announce) {
        let _ = self.announce.set(announce);
    }

    /// Record native publication, including definitive and uncertain refusals. This does not
    /// start another model turn or depend on the bot accurately relaying the result.
    pub(super) fn record_github_review_result(
        &self,
        bot: &str,
        thread: &str,
        ok: bool,
        note: &str,
    ) -> Result<ChatMessage, BotError> {
        let dir = self.thread_dir(bot, thread)?;
        let _guard = self.lock();
        let message = ChatMessage::new(if ok { Author::Bot } else { Author::Error }, note);
        bot_conversation::append(&dir, std::slice::from_ref(&message))?;
        Ok(message)
    }

    /// Keeps, in a thread this engine answers, that a private message went to `peer` or came from it.
    pub fn mark_private(
        &self,
        id: &str,
        thread: &str,
        peer: &str,
        sent: bool,
    ) -> Result<ChatMessage, BotError> {
        let dir = self.thread_dir(id, thread)?;
        let mut message = ChatMessage::new(Author::Bot, "");
        message.private = Some(bot_conversation::PrivateMark {
            peer: peer.to_owned(),
            sent,
        });
        let _guard = self.lock();
        bot_conversation::append(&dir, std::slice::from_ref(&message))?;
        Ok(message)
    }

    /// Queues a note for a bot, for the thread (or channel) the run came from: what changed in its
    /// runs. It is read there on the bot's next turn.
    pub fn wake(&self, session: &SessionKey, note: &str) {
        self.queue(session, Wake::Note(note.to_owned()));
    }

    /// Queues the reports of a bot's runs for the thread they came from. The reports themselves are taken when the
    /// turn comes, so several reports make one turn, and none waiting makes none.
    pub fn wake_reports(&self, session: &SessionKey) {
        self.queue(session, Wake::Reports);
    }

    /// Connects the queue of the chat core. Attached only when it runs the bots' threads.
    pub fn attach_core(&self, deliver: CoreDelivery) {
        let _ = self.core.set(deliver);
    }

    /// Where a picture a bot hands over goes in the chat core.
    pub fn attach_core_busy(&self, busy: CoreBusy) {
        let _ = self.core_busy.set(busy);
    }

    fn answering_in_core(&self, prefix: &str) -> bool {
        self.core_busy.get().is_some_and(|busy| busy(prefix))
    }

    pub fn attach_core_images(&self, show: CoreImages) {
        let _ = self.core_images.set(show);
    }

    pub fn core_attached(&self) -> bool {
        self.core.get().is_some()
    }

    /// Whether the chat core answers `session`, a thread's or a channel member's. Automated threads
    /// and other providers stay on this engine.
    pub fn in_core(&self, session: &SessionKey) -> bool {
        !session.is_trigger_thread() && self.answers_in_core(session.bot())
    }

    /// Whether the chat core answers this bot's direct conversations.
    pub fn answers_in_core(&self, bot: &str) -> bool {
        self.core_attached()
            && BotFolder::existing(&self.bots_dir, bot)
                .ok()
                .and_then(|folder| folder.settings().ok())
                .is_some_and(|settings| {
                    matches!(
                        settings.provider.as_str(),
                        "claude" | "chatgpt" | "opencode"
                    )
                })
    }

    /// Where memory capture reads a conversation of the chat core from.
    pub fn attach_core_said(&self, said: CoreSaid) {
        let _ = self.core_said.set(said);
    }

    /// Connects the reports of the orchestration, which the bot's turns take from.
    pub fn attach_reports(&self, reports: Arc<dyn ReportSource>) {
        let _ = self.reports.set(reports);
    }

    fn queue(&self, session: &SessionKey, wake: Wake) {
        self.wakes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(session.clone())
            .or_default()
            .push_back(wake);
    }

    /// Lets a bot read its queued notes for a thread now, on a thread of its own, unless that thread is
    /// answering. A note that finds it busy waits; the turn that ends the answer runs this again.
    pub fn kick(chat: Arc<BotChat>, session: SessionKey) {
        std::thread::spawn(move || chat.run_wakes(&session));
    }

    /// Runs the queued wakes for a thread, one turn each, and shows each reply it writes. A wake of reports takes the
    /// reports waiting for the thread's runs when its turn comes: none waiting is no turn, and several are one turn.
    fn run_wakes(&self, session: &SessionKey) {
        let bot = session.bot();
        loop {
            let Some(wake) = self.next_wake(session) else {
                return;
            };
            let (note, reports) = match &wake {
                Wake::Note(note) => (note.clone(), None),
                Wake::Reports => match self.take_reports(session) {
                    Some(reports) => (reports.text.clone(), Some(reports)),
                    None => continue,
                },
            };
            if let Some(deliver) = self.core.get().filter(|_| self.in_core(session)) {
                // Stored first, marked as read second: a crash in between repeats a report, never loses it.
                match deliver(session, &note) {
                    Ok(()) => {
                        if let (Some(source), Some(reports)) = (self.reports.get(), &reports) {
                            source.sent(reports);
                        }
                        continue;
                    }
                    Err(error) => {
                        log::error!("could not wake a bot in the chat: {error}");
                        self.give_back(reports.as_ref());
                        return;
                    }
                }
            }
            let thread = match self.thread_for(session) {
                Ok(thread) => thread,
                Err(_) => {
                    self.give_back(reports.as_ref());
                    return;
                }
            };
            // A wake streams its reply, and the queued messages it runs, to the screen as they are written.
            match self.resume(bot, &thread, &note, &mut |piece| {
                self.stream_piece(bot, &thread, piece)
            }) {
                Ok(message) => {
                    if let (Some(source), Some(reports)) = (self.reports.get(), &reports) {
                        source.sent(reports);
                    }
                    if let Some(announce) = self.announce.get() {
                        announce(&bot_thread::key_of(bot, &thread), &message);
                    }
                }
                Err(BotError::Busy) => {
                    self.give_back(reports.as_ref());
                    self.requeue(session, wake);
                    return;
                }
                Err(_) => {
                    self.give_back(reports.as_ref());
                    return;
                }
            }
        }
    }

    /// The reports waiting for the thread's runs, taken for this turn. None without any.
    fn take_reports(&self, session: &SessionKey) -> Option<Reports> {
        self.reports.get()?.take(&session.to_string())
    }

    /// Reports whose turn did not happen are unread again, so the next wake or a check gets them.
    fn give_back(&self, reports: Option<&Reports>) {
        if let (Some(source), Some(reports)) = (self.reports.get(), reports) {
            source.undelivered(reports);
        }
    }

    fn next_wake(&self, session: &SessionKey) -> Option<Wake> {
        self.wakes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(session)?
            .pop_front()
    }

    fn requeue(&self, session: &SessionKey, wake: Wake) {
        self.wakes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(session.clone())
            .or_default()
            .push_front(wake);
    }

    /// The bot's threads, the most recently active first. A bot with none gets its first.
    pub fn threads(&self, id: &str) -> Result<Vec<ThreadSummary>, BotError> {
        bot_thread::list(BotFolder::existing(&self.bots_dir, id)?.dir())
    }

    pub fn folder(&self, id: &str) -> Result<PathBuf, BotError> {
        Ok(BotFolder::existing(&self.bots_dir, id)?.dir().to_path_buf())
    }

    /// Starts a new thread with a bot.
    pub fn create_thread(&self, id: &str) -> Result<ThreadSummary, BotError> {
        bot_thread::create(BotFolder::existing(&self.bots_dir, id)?.dir())
    }

    pub fn rename_thread(
        &self,
        id: &str,
        thread: &str,
        title: &str,
    ) -> Result<ThreadSummary, BotError> {
        bot_thread::rename(
            BotFolder::existing(&self.bots_dir, id)?.dir(),
            thread,
            title,
        )
    }

    /// Removes a thread. One that is answering cannot be removed, since the answer is written in it.
    pub fn delete_thread(&self, id: &str, thread: &str) -> Result<(), BotError> {
        let busy = lock(&self.busy);
        if busy.contains(&turn_key(id, thread))
            || self.answering_in_core(&bot_thread::key_of(id, thread))
        {
            return Err(BotError::Busy);
        }
        bot_thread::delete(BotFolder::existing(&self.bots_dir, id)?.dir(), thread)
    }

    /// Stops the answer a bot is writing in a thread, keeping what it wrote. Returns whether there was one.
    /// A stop that reaches the CLI before it registers the answer is sent again with its first piece.
    pub fn stop(&self, id: &str, thread: &str) -> bool {
        self.request_stop(id, thread, None)
    }

    /// Stops the turn `turn`, and only while it is the one being answered: a turn that already ended, or one
    /// queued after it, is left alone. Returns whether the stop was asked.
    pub fn stop_turn(&self, id: &str, thread: &str, turn: &str) -> bool {
        self.request_stop(id, thread, Some(turn))
    }

    fn request_stop(&self, id: &str, thread: &str, turn: Option<&str>) -> bool {
        let key = turn_key(id, thread);
        let mut runs = lock(&self.runs);
        let Some(run) = runs.get_mut(&key) else {
            return false;
        };
        let other_turn = turn.is_some_and(|turn| run.current.as_deref() != Some(turn));
        if !run.answering || other_turn {
            return false;
        }
        run.stop = true;
        if run.asked {
            self.claude.stop(&SessionKey::thread(id, thread));
        }
        true
    }

    /// Parar e enviar as one operation: the turn `stop` is stopped if it is still the one answered, then `turn`
    /// is queued behind what was queued before it, or answered now when the thread is free. Stopping by the
    /// turn's id keeps a turn that started meanwhile from being stopped by mistake.
    pub fn stop_and_send(
        &self,
        id: &str,
        thread: &str,
        stop: Option<&str>,
        turn: &str,
        text: &str,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Submitted, BotError> {
        if let Some(stop) = stop {
            self.stop_turn(id, thread, stop);
        }
        self.queue_turn(id, thread, turn, text, on_text)
    }

    /// Connects the screen to the pieces of replies that a wake writes. Attached once, at startup.
    pub fn attach_stream(&self, stream: StreamSink) {
        let _ = self.stream.set(stream);
    }

    pub fn attach_activity(&self, notify: ActivityNotify) {
        let _ = self.activity.set(notify);
    }

    pub fn activity(
        &self,
        id: &str,
        thread: &str,
        after: Option<u32>,
        replies: &[String],
    ) -> Result<ActivitySnapshot, BotError> {
        bot_activity::snapshot(&self.thread_dir(id, thread)?, after, replies)
    }

    fn stream_piece(&self, bot: &str, thread: &str, piece: &str) {
        if let Some(stream) = self.stream.get() {
            stream(&bot_thread::key_of(bot, thread), bot, piece);
        }
    }

    /// The thread a run belongs to: the one it is named for, or, for a run that came from a channel or
    /// from a thread that is gone, the bot's most recent thread.
    pub fn thread_for(&self, session: &SessionKey) -> Result<String, BotError> {
        let folder = BotFolder::existing(&self.bots_dir, session.bot())?;
        let label = session.label();
        if bot_thread::dir(folder.dir(), &label).is_ok() {
            return Ok(label);
        }
        bot_thread::latest(folder.dir())
    }

    /// The folder of one of the bot's threads.
    fn thread_dir(&self, id: &str, thread: &str) -> Result<PathBuf, BotError> {
        bot_thread::dir(BotFolder::existing(&self.bots_dir, id)?.dir(), thread)
    }

    /// Copies the thread into the chat's history, once.
    pub fn import_thread(
        &self,
        database: &crate::persistence::Database,
        id: &str,
        thread: &str,
    ) -> Result<(), super::thread_import::ImportError> {
        let dir = self.thread_dir(id, thread)?;
        let _guard = self.lock();
        super::thread_import::import(database, &dir, id, thread)?;
        Ok(())
    }

    pub fn history_page(
        &self,
        id: &str,
        thread: &str,
        before: Option<&str>,
        around: Option<&str>,
        after: Option<&str>,
        limit: u32,
    ) -> Result<bot_conversation::ConversationPage, BotError> {
        let dir = self.thread_dir(id, thread)?;
        let _guard = self.lock();
        let mut page = match (around, after) {
            (Some(anchor), _) => bot_conversation::page_around(&dir, anchor, limit)?,
            (None, Some(cursor)) => bot_conversation::page_after(&dir, cursor, limit)?,
            (None, None) => bot_conversation::page(&dir, before, limit)?,
        };
        if let Some(reply) = self.unpublished_reply(id, thread) {
            page.messages
                .retain(|message| !request_follows(message, &reply));
            page.pending_requests
                .retain(|message| !request_follows(message, &reply));
        }
        Ok(page)
    }

    /// The conversation of a thread, oldest message first.
    pub fn history(&self, id: &str, thread: &str) -> Result<Vec<ChatMessage>, BotError> {
        let dir = self.thread_dir(id, thread)?;
        let _guard = self.lock();
        let mut history = bot_conversation::published_history(&dir)?;
        if let Some(reply) = self.unpublished_reply(id, thread) {
            history.retain(|message| !request_follows(message, &reply));
        }
        Ok(history)
    }

    /// The direct reply still being produced, including the interval between engine completion and its
    /// durable write. History also checks the stored reply, so losing this live state never publishes a request.
    pub(super) fn unpublished_reply(&self, id: &str, thread: &str) -> Option<String> {
        lock(&self.runs).get(&turn_key(id, thread))?.reply.clone()
    }

    /// Sends the user's message in a thread and waits for the bot's answer. `on_text` gets each piece
    /// of the reply as the engine writes it. The message is kept even when the answer fails, and a
    /// failed answer is kept as an error line, so the conversation shows what happened. A thread that is
    /// answering refuses the message with Busy; `queue_turn` takes it instead.
    pub fn send_streaming(
        &self,
        id: &str,
        thread: &str,
        text: &str,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<BotReply, BotError> {
        self.send_turn(id, thread, &Uuid::new_v4().to_string(), text, on_text)
    }

    /// Sends a message as turn `turn` and waits for its answer, refused with Busy while the thread is
    /// answering. The turn's id is its message's id, so sending the same turn again keeps one message.
    pub fn send_turn(
        &self,
        id: &str,
        thread: &str,
        turn: &str,
        text: &str,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<BotReply, BotError> {
        match self.admit(
            id,
            thread,
            Draft {
                turn,
                text,
                image: None,
            },
            false,
            on_text,
        )? {
            Submitted::Answered { reply } => Ok(reply),
            Submitted::Queued => Err(BotError::Busy),
        }
    }

    /// Sends a message as turn `turn`. A free thread answers it now, then runs what is queued behind it;
    /// a thread that is answering takes the message into its queue and returns at once.
    pub fn queue_turn(
        &self,
        id: &str,
        thread: &str,
        turn: &str,
        text: &str,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Submitted, BotError> {
        self.admit(
            id,
            thread,
            Draft {
                turn,
                text,
                image: None,
            },
            true,
            on_text,
        )
    }

    pub(super) fn queue_image_turn(
        &self,
        id: &str,
        thread: &str,
        turn: &str,
        text: &str,
        image: &PreparedImage,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Submitted, BotError> {
        self.admit(
            id,
            thread,
            Draft {
                turn,
                text,
                image: Some(image),
            },
            true,
            on_text,
        )
    }

    /// Only a card previously saved in this conversation can be opened.
    pub(super) fn read_image(
        &self,
        id: &str,
        thread: &str,
        image: &str,
    ) -> Result<crate::files::file_image::FileImage, BotError> {
        let (dir, card) = self.image_card(id, thread, image)?;
        bot_image::read(&dir, &card.id)
    }

    pub(super) fn image_for_save(
        &self,
        id: &str,
        thread: &str,
        image: &str,
    ) -> Result<(String, Vec<u8>), BotError> {
        let (dir, card) = self.image_card(id, thread, image)?;
        Ok((card.name, bot_image::read_bytes(&dir, &card.id)?))
    }

    fn image_card(
        &self,
        id: &str,
        thread: &str,
        image: &str,
    ) -> Result<(PathBuf, ChatImage), BotError> {
        let dir = self.thread_dir(id, thread)?;
        let _guard = self.lock();
        let card = bot_conversation::read(&dir)?
            .into_iter()
            .filter_map(|one| one.image)
            .find(|card| card.id == image)
            .ok_or(BotError::ImageUnavailable)?;
        Ok((dir, card))
    }

    /// One local attachment per active, non-confidential turn. This is not a chat send or a
    /// provider request, and the image never goes back into a later prompt.
    pub(super) fn publish_image(
        &self,
        id: &str,
        thread: &str,
        name: &str,
        mime: &str,
        bytes: &[u8],
    ) -> Result<ChatMessage, BotError> {
        let dir = self.thread_dir(id, thread)?;
        if bytes.len() > bot_image::MAX_IMAGE_BYTES {
            return Err(BotError::InvalidImage);
        }
        let prepared = PreparedImage::new(name, mime, bytes.to_vec())?;
        let session = SessionKey::thread(id, thread);
        if let Some(show) = self.core_images.get().filter(|_| self.in_core(&session)) {
            let (name, image) = prepared.into_shown();
            show(&bot_thread::key_of(id, thread), name, image);
            return Ok(ChatMessage::new(Author::Bot, ""));
        }
        let message = {
            let _guard = self.lock();
            let mut turn = None;
            self.with_run(&turn_key(id, thread), |run| {
                if run.answering && run.asked && !run.stop {
                    turn = run.current.clone();
                }
            });
            let turn = turn.ok_or(BotError::ImagePublicationDenied)?;
            if confidential_ledger::read(&dir)?.is_confidential()
                || self.claude.plan_of(id).confidential
            {
                return Err(BotError::ImagePublicationDenied);
            }
            let message_id = format!("{turn}:image");
            if bot_conversation::read(&dir)?
                .iter()
                .any(|message| message.id == message_id)
            {
                return Err(BotError::ImagePublicationDenied);
            }
            let image = prepared.save(&dir, None)?;
            let mut message = ChatMessage::with_id(&message_id, Author::Bot, "");
            let image_id = image.id.clone();
            message.image = Some(image);
            if let Err(error) = bot_conversation::append(&dir, std::slice::from_ref(&message)) {
                bot_image::remove(&dir, &image_id);
                return Err(error);
            }
            message
        };
        if let Some(announce) = self.announce.get() {
            announce(&bot_thread::key_of(id, thread), &message);
        }
        Ok(message)
    }

    /// Whether a thread holds protected content, marked or planned to run protected. A branch or an export of
    /// it must refuse: its copy would carry what the conversation marks as protected.
    pub fn thread_is_confidential(&self, id: &str, thread: &str) -> Result<bool, BotError> {
        let folder = BotFolder::existing(&self.bots_dir, id)?;
        let dir = bot_thread::dir(folder.dir(), thread)?;
        let _guard = self.lock();
        Ok(confidential_ledger::read(&dir)?.is_confidential())
    }

    /// Asks again for an interrupted turn, on purpose. It keeps its place in the queue, so it runs after the
    /// turns queued before it, and at once when the thread is free. Only an interrupted turn can be asked again.
    pub fn retry(
        &self,
        id: &str,
        thread: &str,
        turn: &str,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Submitted, BotError> {
        let mut busy = lock(&self.busy);
        let folder = BotFolder::existing(&self.bots_dir, id)?;
        let key = turn_key(id, thread);
        let dir = bot_thread::dir(folder.dir(), thread)?;
        if busy.contains(&key) {
            {
                let _store = self.lock();
                requeue(&dir, turn)?;
            }
            drop(busy);
            self.notify(id, thread);
            return Ok(Submitted::Queued);
        }
        let claim = {
            let _store = self.lock();
            settle_thread(&dir)?;
            requeue(&dir, turn)?;
            self.claim_locked(&mut busy, key)
        };
        drop(busy);
        self.notify(id, thread);
        self.serve(claim, &folder, id, thread, turn, on_text)
    }

    /// Takes a queued message out of the queue before its turn starts. A turn that already started, or was
    /// answered, is no longer queued and is refused. A retried turn goes back to interrupted.
    pub fn cancel(&self, id: &str, thread: &str, turn: &str) -> Result<(), BotError> {
        let folder = BotFolder::existing(&self.bots_dir, id)?;
        let dir = bot_thread::dir(folder.dir(), thread)?;
        {
            let _store = self.lock();
            let mut turns = bot_turn::read(&dir)?;
            let at = turns
                .iter()
                .position(|record| record.question.id == turn && record.state == TurnState::Queued)
                .ok_or(BotError::NotQueued)?;
            let mut removed_image = None;
            if bot_conversation::read(&dir)?
                .iter()
                .any(|message| message.id == turn)
            {
                turns[at].state = TurnState::Interrupted;
            } else {
                removed_image = turns.remove(at).question.image;
                let mut ledger = confidential_ledger::read(&dir)?;
                ledger.drop_plan(turn);
                ledger.unmark(turn);
                confidential_ledger::write(&dir, &ledger)?;
            }
            bot_turn::write(&dir, &turns)?;
            if let Some(image) = removed_image {
                bot_image::remove(&dir, &image.id);
            }
        }
        self.notify(id, thread);
        Ok(())
    }

    /// Runs the queue of a free thread, as after the app was reopened: queued messages run in order, and
    /// interrupted ones wait for the person's retry. A thread that is answering runs its queue as it goes.
    pub fn run_queue(
        &self,
        id: &str,
        thread: &str,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<(), BotError> {
        let mut busy = lock(&self.busy);
        let folder = BotFolder::existing(&self.bots_dir, id)?;
        let key = turn_key(id, thread);
        if busy.contains(&key) || lynx_core::bots::bot_move::moving(folder.dir()).is_some() {
            return Ok(());
        }
        let dir = bot_thread::dir(folder.dir(), thread)?;
        let mut claim = {
            let _store = self.lock();
            settle_thread(&dir)?;
            self.claim_locked(&mut busy, key)
        };
        drop(busy);
        self.drain(&mut claim, &folder, id, thread, on_text)
    }

    /// The turns of a thread that are not finished, oldest first: queued, running, or interrupted.
    pub fn turns(&self, id: &str, thread: &str) -> Result<Vec<TurnRecord>, BotError> {
        let dir = self.thread_dir(id, thread)?;
        let _guard = self.lock();
        bot_turn::read(&dir)
    }

    /// Connects the screen to the changes of a thread's turns, so it reads them again. Called with the
    /// thread's key; it must not call back into the chat.
    pub fn attach_turns_changed(&self, changed: TurnsChanged) {
        let _ = self.turns_changed.set(changed);
    }

    /// Sends the turn's state to the screen, if it is listening.
    pub(super) fn notify(&self, id: &str, thread: &str) {
        if let Some(changed) = self.turns_changed.get() {
            changed(&bot_thread::key_of(id, thread));
        }
    }

    /// Admits a message as turn `turn`. A free thread runs its queue, this message included, and answers
    /// through `on_text`. A thread that is answering takes the message into its queue when `queue` is set,
    /// and refuses it with Busy when not. A message already known is never kept twice.
    fn admit(
        &self,
        id: &str,
        thread: &str,
        draft: Draft<'_>,
        queue: bool,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Submitted, BotError> {
        let Draft { turn, text, image } = draft;
        let text = text.trim();
        if (text.is_empty() && image.is_none()) || text.chars().count() > MAX_MESSAGE {
            return Err(BotError::InvalidMessage);
        }
        let mut busy = lock(&self.busy);
        let folder = BotFolder::existing(&self.bots_dir, id)?;
        let key = turn_key(id, thread);
        let dir = bot_thread::dir(folder.dir(), thread)?;
        let question = ChatMessage::with_id(turn, Author::User, text);
        if busy.contains(&key) {
            {
                let _store = self.lock();
                match lookup(&dir, turn)? {
                    Found::Answered(reply) => return Ok(answered(&reply)),
                    Found::Queued => return Ok(Submitted::Queued),
                    Found::New if queue => {
                        self.admit_plan(id, &dir, turn)?;
                        enqueue_image(&dir, &folder, &question, image)?;
                    }
                    Found::New | Found::Running => return Err(BotError::Busy),
                    Found::Interrupted => return Err(BotError::TurnInterrupted),
                }
            }
            drop(busy);
            self.notify(id, thread);
            return Ok(Submitted::Queued);
        }
        let claim = {
            let _store = self.lock();
            settle_thread(&dir)?;
            match lookup(&dir, turn)? {
                Found::Answered(reply) => return Ok(answered(&reply)),
                Found::Interrupted => return Err(BotError::TurnInterrupted),
                Found::Running => return Err(BotError::Busy),
                Found::New => {
                    self.admit_plan(id, &dir, turn)?;
                    enqueue_image(&dir, &folder, &question, image)?;
                }
                Found::Queued => {}
            }
            self.claim_locked(&mut busy, key)
        };
        drop(busy);
        self.notify(id, thread);
        self.serve(claim, &folder, id, thread, turn, on_text)
    }

    /// Runs the queue of a claimed thread, then tells what became of `turn`. A turn answered stays answered
    /// even when a later one fails. A turn neither answered nor failed was cancelled before it started.
    fn serve(
        &self,
        mut claim: Claim<'_>,
        folder: &BotFolder,
        id: &str,
        thread: &str,
        turn: &str,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Submitted, BotError> {
        let drained = self.drain(&mut claim, folder, id, thread, on_text);
        let dir = bot_thread::dir(folder.dir(), thread)?;
        if let Found::Answered(reply) = lookup(&dir, turn)? {
            return Ok(answered(&reply));
        }
        drained?;
        Err(BotError::NotQueued)
    }

    /// Answers the queued turns of a claimed thread, in order, until none is left. Each dispatch and each
    /// answer is announced, so the screen reads the turns again.
    fn drain(
        &self,
        claim: &mut Claim<'_>,
        folder: &BotFolder,
        id: &str,
        thread: &str,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<(), BotError> {
        let dir = bot_thread::dir(folder.dir(), thread)?;
        let settings = folder.settings()?;
        while let Some(next) = claim.next(folder.dir(), &dir, thread)? {
            self.notify(id, thread);
            let (plan, ledger) = self.plan_for_turn(id, &dir, &next.turn)?;
            let history = visible(&ledger, &plan, next.before);
            let text = if next.text.is_empty() && next.image.is_some() {
                "Veja a imagem anexada pela pessoa."
            } else {
                &next.text
            };
            let prompt = engine_prompt(folder.dir(), &settings, text, &history);
            let trace = TurnTrace::begin(
                &dir,
                bot_thread::key_of(id, thread),
                id,
                bot_turn::reply_id(&next.turn),
                plan.confidential,
                self.activity.get().cloned(),
            );
            let answer = trace.observe(|| match next.image {
                None => self.ask(id, thread, &prompt, &plan, on_text),
                Some(image) => match (image.provider, bot_image::read(&dir, &image.id)) {
                    (Some(provider), Ok(file)) => self.ask_with_image(
                        id,
                        thread,
                        &prompt,
                        &plan,
                        Some(&TurnImage {
                            provider,
                            data: file.data,
                        }),
                        on_text,
                    ),
                    _ => image_error(
                        "The attached image is no longer available. Please attach it again.",
                    ),
                },
            });
            self.record_answer(&dir, &next.turn, &answer)?;
            claim.published();
            trace.finish(&answer);
            self.notify(id, thread);
        }
        Ok(())
    }

    /// Writes a turn's answer under the turn's message. The turn is over only once the answer is in the
    /// conversation, and only then does it leave the turns file.
    fn record_answer(&self, dir: &Path, turn: &str, answer: &ClaudeAnswer) -> Result<(), BotError> {
        let mut reply = reply_of(answer);
        reply.id = bot_turn::reply_id(turn);
        // Under the message it answers: a request the bot made during the turn was saved before it.
        let _guard = self.lock();
        bot_conversation::insert_after(dir, turn, &reply)?;
        let mut turns = bot_turn::read(dir)?;
        turns.retain(|record| record.question.id != turn);
        bot_turn::write(dir, &turns)?;
        // The plan stays until the answer is in: an interrupted turn runs again under the plan it was given.
        let mut ledger = confidential_ledger::read(dir)?;
        ledger.drop_plan(turn);
        confidential_ledger::write(dir, &ledger)
    }

    /// The plan a queued turn runs with: the plan it was admitted with, narrowed to what the bot may use now.
    /// It is written down, with its marks, before the engine runs, so the mark is the mode the run gets.
    fn plan_for_turn(
        &self,
        id: &str,
        dir: &Path,
        turn: &str,
    ) -> Result<(TurnPlan, Ledger), BotError> {
        let _guard = self.lock();
        let mut ledger = confidential_ledger::read(dir)?;
        let reply = bot_turn::reply_id(turn);
        let given = if ledger.is_marked(turn) || ledger.is_marked(&reply) {
            TurnPlan::sealed()
        } else {
            ledger.plan_of(turn).cloned().unwrap_or_else(TurnPlan::open)
        };
        let plan = narrow(&given, &self.claude.plan_of(id));
        if plan.confidential {
            ledger.mark(turn);
            ledger.mark(&reply);
        }
        ledger.set_plan(turn, plan.clone());
        confidential_ledger::write(dir, &ledger)?;
        Ok((plan, ledger))
    }

    /// Writes a new turn's plan and mark before the turn is queued, so the plan is on record before any engine runs.
    /// The caller holds the file lock.
    fn admit_plan(&self, id: &str, dir: &Path, turn: &str) -> Result<(), BotError> {
        let plan = self.claude.plan_of(id);
        let mut ledger = confidential_ledger::read(dir)?;
        if plan.confidential {
            ledger.mark(turn);
        }
        ledger.set_plan(turn, plan);
        confidential_ledger::write(dir, &ledger)
    }

    /// Asks the engine for an answer, unless the person stopped it before the engine was asked. A stop that
    /// reached the CLI before it registered the answer is sent again with the first piece it writes.
    fn ask(
        &self,
        id: &str,
        thread: &str,
        prompt: &str,
        plan: &TurnPlan,
        on_text: &mut dyn FnMut(&str),
    ) -> ClaudeAnswer {
        self.ask_with_image(id, thread, prompt, plan, None, on_text)
    }

    fn ask_with_image(
        &self,
        id: &str,
        thread: &str,
        prompt: &str,
        plan: &TurnPlan,
        image: Option<&TurnImage>,
        on_text: &mut dyn FnMut(&str),
    ) -> ClaudeAnswer {
        let key = turn_key(id, thread);
        let session = SessionKey::thread(id, thread);
        if !self.enter_engine(&key) {
            self.leave_engine(&key);
            return ClaudeAnswer {
                ok: true,
                text: String::new(),
                stopped: true,
            };
        }
        let mut relay = |piece: &str| {
            on_text(piece);
            if self.stop_requested(&key) {
                self.claude.stop(&session);
            }
        };
        let answer = match image {
            Some(image) => self
                .claude
                .ask_image(&session, prompt, plan, image, &mut relay),
            None => self.claude.ask_planned(&session, prompt, plan, &mut relay),
        };
        self.leave_engine(&key);
        answer
    }

    /// Marks the engine as asked for the thread's answer. False when the person stopped it first.
    fn enter_engine(&self, key: &str) -> bool {
        let mut allowed = true;
        self.with_run(key, |run| {
            if run.stop {
                allowed = false;
            } else {
                run.asked = true;
            }
        });
        allowed
    }

    /// The engine is done with the answer: a stop no longer reaches it. The turn stays as the one last
    /// answered, so a stop aimed at it finds nothing to stop, while one aimed at a later turn does not.
    fn leave_engine(&self, key: &str) {
        self.with_run(key, |run| {
            run.answering = false;
            run.asked = false;
            run.stop = false;
        });
    }

    fn stop_requested(&self, key: &str) -> bool {
        lock(&self.runs).get(key).is_some_and(|run| run.stop)
    }

    fn with_run(&self, key: &str, change: impl FnOnce(&mut Run)) {
        if let Some(run) = lock(&self.runs).get_mut(key) {
            change(run);
        }
    }

    /// Makes a thread claimed, the caller holding the busy lock: its key, and a run that starts idle.
    fn claim_locked(&self, busy: &mut HashSet<String>, key: String) -> Claim<'_> {
        busy.insert(key.clone());
        lock(&self.runs).insert(key.clone(), Run::default());
        Claim {
            chat: self,
            key,
            released: false,
        }
    }

    /// Gives a thread back, the caller holding the busy lock.
    fn unclaim(&self, busy: &mut HashSet<String>, key: &str) {
        busy.remove(key);
        lock(&self.runs).remove(key);
    }

    /// Settles the turns every thread left running when the app stopped. It runs once at startup, before any
    /// message can be sent, and nothing is answered again here.
    pub fn recover(&self) {
        let Ok(bots) = bot_folder::list(&self.bots_dir) else {
            return;
        };
        for bot in bots {
            let Ok(folder) = BotFolder::existing(&self.bots_dir, &bot.id) else {
                continue;
            };
            for thread in bot_thread::ids(folder.dir()) {
                let Ok(dir) = bot_thread::dir(folder.dir(), &thread) else {
                    continue;
                };
                let busy = lock(&self.busy);
                if busy.contains(&turn_key(&bot.id, &thread)) {
                    continue;
                }
                if let Err(error) = self.settle_turns(&dir) {
                    log::error!("could not settle the turns of {}: {error}", bot.id);
                }
            }
        }
    }

    /// Settles one thread's turns, under the lock that keeps its conversation and its turns in step.
    fn settle_turns(&self, dir: &Path) -> Result<(), BotError> {
        let _guard = self.lock();
        settle_thread(dir)
    }

    /// Wakes a bot in a thread, after the person answered its request or something happened in its
    /// runs. The bot answers `note` with the thread's conversation so far. Only its answer is kept:
    /// `note` is Lynx's, not a message the person wrote. The queue the thread holds runs after it.
    pub fn resume(
        &self,
        id: &str,
        thread: &str,
        note: &str,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<ChatMessage, BotError> {
        let (folder, mut claim) = self.begin(id, thread)?;
        let dir = bot_thread::dir(folder.dir(), thread)?;
        let settings = folder.settings()?;
        // A resume is no queued turn: it runs under the bot's plan now, and its reply is marked before the engine runs.
        let plan = self.claude.plan_of(id);
        let reply_id = bot_turn::reply_id(&Uuid::new_v4().to_string());
        let prompt = {
            let _guard = self.lock();
            let mut ledger = confidential_ledger::read(&dir)?;
            if plan.confidential {
                ledger.mark(&reply_id);
                confidential_ledger::write(&dir, &ledger)?;
            }
            let history = visible(&ledger, &plan, bot_conversation::read(&dir)?);
            let lines = bot_conversation::lines(&history, &|turn| match turn.author {
                Author::User => "Pessoa".to_owned(),
                _ => settings.name.clone(),
            });
            let now = turn_note::note(
                Local::now().fixed_offset(),
                &settings.name,
                settings.team.as_deref(),
                &[],
            );
            format!(
                "{now}\n\nConversa até agora, da mais antiga para a mais nova:\n{lines}\n\n[Lynx] {note}"
            )
        };
        claim.answering(None, reply_id.clone());
        let trace = TurnTrace::begin(
            &dir,
            bot_thread::key_of(id, thread),
            id,
            reply_id.clone(),
            plan.confidential,
            self.activity.get().cloned(),
        );
        let answer = trace.observe(|| self.ask(id, thread, &prompt, &plan, on_text));
        let mut reply = reply_of(&answer);
        reply.id = reply_id;
        self.record_wake_reply(&dir, &claim, &reply)?;
        trace.finish(&answer);
        self.notify(id, thread);
        if let Err(error) = self.drain(&mut claim, &folder, id, thread, on_text) {
            log::error!("could not run the queue of {id}: {error}");
        }
        Ok(reply)
    }

    /// Adds a note to the bot's memory, dated today.
    pub fn memory_add(&self, id: &str, entry: &str) -> Result<bot_memory::Added, BotError> {
        let folder = BotFolder::existing(&self.bots_dir, id)?;
        let today = Local::now().format("%Y-%m-%d").to_string();
        bot_memory::add(folder.dir(), entry, &today)
    }

    /// Removes the notes of the bot's memory that mention `snippet`.
    pub fn memory_remove(&self, id: &str, snippet: &str) -> Result<usize, BotError> {
        let folder = BotFolder::existing(&self.bots_dir, id)?;
        bot_memory::remove(folder.dir(), snippet)
    }

    /// A topic of the bot's memory.
    pub fn topic_read(&self, id: &str, topic: &str) -> Result<String, BotError> {
        let folder = BotFolder::existing(&self.bots_dir, id)?;
        bot_topics::read(folder.dir(), topic)
    }

    /// Adds a note to a topic of the bot's memory, dated today, creating the topic when it is new.
    pub fn topic_add(
        &self,
        id: &str,
        topic: &str,
        title: Option<&str>,
        aliases: Option<&str>,
        entry: &str,
    ) -> Result<(), BotError> {
        let folder = BotFolder::existing(&self.bots_dir, id)?;
        let today = Local::now().format("%Y-%m-%d").to_string();
        bot_topics::append(folder.dir(), topic, title, aliases, entry, &today)
    }

    /// Replaces a topic of the bot's memory.
    pub fn topic_write(&self, id: &str, topic: &str, text: &str) -> Result<(), BotError> {
        let folder = BotFolder::existing(&self.bots_dir, id)?;
        bot_topics::write(folder.dir(), topic, text)
    }

    /// The command patterns a bot may run.
    pub fn commands(&self, id: &str) -> Result<Vec<String>, BotError> {
        command_permissions::allowed(&self.bots_dir, id)
    }

    /// The projects a bot may read and coordinate workers in.
    pub fn grants(&self, id: &str) -> Result<Vec<Grant>, BotError> {
        // Only a bot the chat core answers is autonomous; the others keep what the person granted.
        let Some(repos) = self.all_projects.get().filter(|_| self.answers_in_core(id)) else {
            return bot_folder::grants(&self.bots_dir, id);
        };
        Ok(repos
            .repos()
            .into_iter()
            .map(|repo| Grant {
                id: repo.id,
                name: repo.name,
            })
            .collect())
    }

    pub fn open_all_projects(&self, repos: Arc<dyn RegisteredRepos>) {
        let _ = self.all_projects.set(repos);
    }

    pub(super) fn prepare_configuration(
        &self,
        id: &str,
        change: &mut ConfigurationChange,
    ) -> Result<Vec<String>, BotError> {
        change.prepare(&self.bots_dir, id)
    }

    /// Asks the person for a permission, in the thread the run belongs to (`label`). A request still
    /// waiting is not asked again. The message that asks is kept in the conversation, so the chat shows it with
    /// its buttons.
    pub fn request_access(
        &self,
        session: &SessionKey,
        mut request: AccessRequest,
        reason: &str,
    ) -> Result<RequestOutcome, BotError> {
        let id = session.bot();
        let thread = self.thread_for(session)?;
        let dir = self.thread_dir(id, &thread)?;
        let _guard = self.lock();
        let history = bot_conversation::read(&dir)?;
        let unpublished = self.unpublished_reply(id, &thread);
        let waiting = history.iter().any(|turn| {
            turn.request.as_ref().is_some_and(|asked| {
                asked.state == AccessState::Pending
                    && asked.same_ask(&request)
                    && (asked
                        .after_reply
                        .as_deref()
                        .is_some_and(|reply| unpublished.as_deref() == Some(reply))
                        || request_has_completed_reply(asked, &history))
            })
        });
        if waiting {
            return Ok(RequestOutcome::AlreadyAsked);
        }
        // Channel requests returned to a direct chat are not part of a direct reply there.
        request.after_reply = if matches!(session, SessionKey::Thread { thread: label, .. } if *label == thread)
        {
            unpublished
        } else {
            None
        };
        let after_reply = request.after_reply.clone();
        let message = ChatMessage::new(Author::Bot, reason)
            .spoken_by(id)
            .requesting(request);
        bot_conversation::append(&dir, std::slice::from_ref(&message))?;
        if let Some(reply) = after_reply {
            self.with_run(&turn_key(id, &thread), |run| {
                if run.reply.as_ref() == Some(&reply) && run.first_request.is_none() {
                    run.first_request = Some(message.id.clone());
                }
            });
        }
        Ok(RequestOutcome::Asked(Box::new(message), thread))
    }

    /// Answers a pending request once. The approved effect uses the stored proposal under the
    /// same lock as the decision so a concurrent refusal or second approval cannot overtake it.
    pub(super) fn resolve_request<T>(
        &self,
        id: &str,
        thread: &str,
        message_id: &str,
        state: AccessState,
        apply: impl FnOnce(&AccessRequest) -> Result<T, BotError>,
    ) -> Result<T, BotError> {
        let dir = self.thread_dir(id, thread)?;
        let _guard = self.lock();
        let mut history = bot_conversation::read(&dir)?;
        if self.unpublished_reply(id, thread).is_some_and(|reply| {
            history
                .iter()
                .any(|message| message.id == message_id && request_follows(message, &reply))
        }) {
            return Err(BotError::Busy);
        }
        let index = history
            .iter()
            .position(|turn| turn.id == message_id)
            .ok_or(BotError::UnknownRequest)?;
        let asked = history[index]
            .request
            .as_ref()
            .filter(|asked| {
                asked.state == AccessState::Pending && request_has_completed_reply(asked, &history)
            })
            .ok_or(BotError::UnknownRequest)?;
        let outcome = apply(asked)?;
        history[index]
            .request
            .as_mut()
            .ok_or(BotError::UnknownRequest)?
            .state = state;
        bot_conversation::write(&dir, &history)?;
        Ok(outcome)
    }

    /// Whether this engine is answering in any thread of the bot.
    pub fn occupied(&self, id: &str) -> bool {
        let prefix = format!("{id}:");
        lock(&self.busy).iter().any(|key| key.starts_with(&prefix))
    }

    /// Removes a bot and its conversation. A bot that is answering, in any thread, cannot be removed until
    /// it has finished.
    pub fn delete(&self, id: &str) -> Result<(), BotError> {
        let busy = lock(&self.busy);
        let prefix = format!("{id}:");
        if busy.iter().any(|key| key.starts_with(&prefix))
            || self.answering_in_core(&format!("bot:{id}:"))
        {
            return Err(BotError::Busy);
        }
        bot_folder::delete(&self.bots_dir, id)
    }

    /// Checks the bot exists and claims one of its threads for a run, so a delete or a second answer in the
    /// same thread waits for this one. Turns left running are settled first.
    fn begin(&self, id: &str, thread: &str) -> Result<(BotFolder, Claim<'_>), BotError> {
        let mut busy = lock(&self.busy);
        let folder = BotFolder::existing(&self.bots_dir, id)?;
        let key = turn_key(id, thread);
        if busy.contains(&key) {
            return Err(BotError::Busy);
        }
        if let Ok(dir) = bot_thread::dir(folder.dir(), thread) {
            self.settle_turns(&dir)?;
        }
        Ok((folder, self.claim_locked(&mut busy, key)))
    }

    fn record_wake_reply(
        &self,
        dir: &Path,
        claim: &Claim<'_>,
        reply: &ChatMessage,
    ) -> Result<(), BotError> {
        let _guard = self.lock();
        let first = lock(&self.runs)
            .get(&claim.key)
            .and_then(|run| run.first_request.clone());
        if let Some(first) = first {
            bot_conversation::insert_before(dir, &first, reply)?;
        } else {
            bot_conversation::append(dir, std::slice::from_ref(reply))?;
        }
        claim.published();
        Ok(())
    }

    #[cfg(test)]
    fn record(&self, dir: &Path, messages: &[ChatMessage]) -> Result<(), BotError> {
        let _guard = self.lock();
        bot_conversation::append(dir, messages)
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.file.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(super) fn request_follows(message: &ChatMessage, reply: &str) -> bool {
    message
        .request
        .as_ref()
        .and_then(|request| request.after_reply.as_deref())
        == Some(reply)
}

fn request_has_completed_reply(request: &AccessRequest, history: &[ChatMessage]) -> bool {
    // A stopped or failed reply still settles its card; only a reply that never landed hides it.
    bot_conversation::reply_settles(request, history)
}

/// A reply, as it is kept: what the bot wrote, what it wrote before the person stopped it, or the
/// reason there is none.
pub(super) fn reply_of(answer: &ClaudeAnswer) -> ChatMessage {
    if answer.stopped {
        ChatMessage::new(Author::Bot, &answer.text).stopped()
    } else if answer.ok {
        ChatMessage::new(Author::Bot, &answer.text)
    } else {
        ChatMessage::new(Author::Error, &answer.text)
    }
}

/// What a claimed thread is doing: whether a turn is being answered, and what the person asked of it.
#[derive(Default)]
struct Run {
    /// A turn is being answered: dispatched, or a wake is running. A stop only means something then.
    answering: bool,
    /// The queued turn last dispatched, which a stop aimed at a turn is checked against. A wake has none.
    current: Option<String>,
    /// Identity of the reply while it is produced and written, for ordering its requests.
    reply: Option<String>,
    /// The first request produced by the reply. Wakes insert their answer before it.
    first_request: Option<String>,
    /// The person asked to stop the answer.
    stop: bool,
    /// The engine has been asked for this answer, so a stop reaches it through the engine.
    asked: bool,
}

/// Holds a thread for one run. Only the holder asks the engine, one turn at a time. It gives the thread back
/// in `next`, under the locks an admission takes, so a message queued meanwhile never waits unrun. Dropped by
/// an error, it gives the thread back too, and what is queued stays queued.
struct Claim<'a> {
    chat: &'a BotChat,
    key: String,
    released: bool,
}

impl Claim<'_> {
    /// Marks the claimed thread as answering `turn`, or a wake with no turn: a stop reaches it from now on.
    fn answering(&self, turn: Option<String>, reply: String) {
        self.chat.with_run(&self.key, |run| {
            run.answering = true;
            run.current = turn;
            run.reply = Some(reply);
            run.first_request = None;
        });
    }

    fn published(&self) {
        self.chat.with_run(&self.key, |run| run.reply = None);
    }

    /// The next queued turn, which is now running, or None when none is left: the thread is then given back.
    /// Both happen under the locks an admission takes, so a message queued meanwhile is never left unrun.
    fn next(
        &mut self,
        bot_dir: &Path,
        dir: &Path,
        thread: &str,
    ) -> Result<Option<Dispatch>, BotError> {
        let chat = self.chat;
        let mut busy = lock(&chat.busy);
        let _store = chat.lock();
        let mut turns = bot_turn::read(dir)?;
        let Some(record) = turns
            .iter_mut()
            .find(|record| record.state == TurnState::Queued)
        else {
            chat.unclaim(&mut busy, &self.key);
            self.released = true;
            return Ok(None);
        };
        record.state = TurnState::Running;
        let question = record.question.clone();
        bot_conversation::discard_unpublished_requests(dir)?;
        let history = bot_conversation::read(dir)?;
        let before = match history.iter().position(|message| message.id == question.id) {
            Some(at) => history[..at].to_vec(),
            None => history,
        };
        bot_turn::write(dir, &turns)?;
        bot_conversation::append(dir, std::slice::from_ref(&question))?;
        if before.is_empty() {
            let title = question
                .image
                .as_ref()
                .filter(|_| question.text.is_empty())
                .map_or(question.text.as_str(), |image| image.name.as_str());
            bot_thread::title_from_first_message(bot_dir, thread, title);
        }
        self.answering(Some(question.id.clone()), bot_turn::reply_id(&question.id));
        Ok(Some(Dispatch {
            turn: question.id,
            text: question.text,
            image: question.image,
            before,
        }))
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        if !self.released {
            let mut busy = lock(&self.chat.busy);
            self.chat.unclaim(&mut busy, &self.key);
        }
    }
}

struct Draft<'a> {
    turn: &'a str,
    text: &'a str,
    image: Option<&'a PreparedImage>,
}

fn image_error(text: &str) -> ClaudeAnswer {
    ClaudeAnswer {
        ok: false,
        text: text.to_owned(),
        stopped: false,
    }
}

/// The next queued turn, now running: its id, its text, and the conversation before it.
struct Dispatch {
    turn: String,
    text: String,
    image: Option<ChatImage>,
    before: Vec<ChatMessage>,
}

/// What became of a message the person sent: answered now, or waiting in the thread's queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum Submitted {
    Answered { reply: BotReply },
    Queued,
}

/// Where a message stands in its thread.
enum Found {
    New,
    Queued,
    Running,
    Interrupted,
    Answered(Box<ChatMessage>),
}

/// Where a message sent under `turn` stands in its thread. The caller holds the file lock.
fn lookup(dir: &Path, turn: &str) -> Result<Found, BotError> {
    let history = bot_conversation::read(dir)?;
    if let Some(reply) = history
        .iter()
        .find(|message| message.id == bot_turn::reply_id(turn))
    {
        return Ok(Found::Answered(Box::new(reply.clone())));
    }
    let turns = bot_turn::read(dir)?;
    if let Some(record) = turns.iter().find(|record| record.question.id == turn) {
        return Ok(match record.state {
            TurnState::Queued => Found::Queued,
            TurnState::Running => Found::Running,
            TurnState::Interrupted => Found::Interrupted,
        });
    }
    // A message with neither an answer nor a turn is one an older version cut short.
    Ok(if history.iter().any(|message| message.id == turn) {
        Found::Interrupted
    } else {
        Found::New
    })
}

/// Settles the turns a thread left running: nothing answers for them now, so each is interrupted, or is done
/// when its answer is in the conversation. Queued turns wait as they are. The caller holds the file lock.
fn settle_thread(dir: &Path) -> Result<(), BotError> {
    bot_conversation::discard_unpublished_requests(dir)?;
    let mut turns = bot_turn::read(dir)?;
    if !turns.iter().any(|turn| turn.state == TurnState::Running) {
        return Ok(());
    }
    let mut history = bot_conversation::read(dir)?;
    bot_turn::settle(&mut history, &mut turns);
    bot_conversation::write(dir, &history)?;
    bot_turn::write(dir, &turns)
}

/// Keeps a new message as queued, at the end of the thread's turns. It reaches the conversation when its turn
/// starts, so a message cancelled before then leaves nothing behind.
fn enqueue(dir: &Path, question: &ChatMessage) -> Result<(), BotError> {
    let mut turns = bot_turn::read(dir)?;
    turns.push(TurnRecord {
        question: question.clone(),
        state: TurnState::Queued,
    });
    bot_turn::write(dir, &turns)
}

fn enqueue_image(
    dir: &Path,
    folder: &BotFolder,
    question: &ChatMessage,
    image: Option<&PreparedImage>,
) -> Result<(), BotError> {
    let Some(image) = image else {
        return enqueue(dir, question);
    };
    let provider = folder.settings()?.provider;
    if !matches!(provider.as_str(), "claude" | "chatgpt" | "opencode") {
        return Err(BotError::InvalidProvider);
    }
    let mut question = question.clone();
    let card = image.save(dir, Some(provider))?;
    let id = card.id.clone();
    question.image = Some(card);
    if let Err(error) = enqueue(dir, &question) {
        bot_image::remove(dir, &id);
        return Err(error);
    }
    Ok(())
}

/// Puts an interrupted turn back in the queue, where it was, for the person's retry.
fn requeue(dir: &Path, turn: &str) -> Result<(), BotError> {
    let mut turns = bot_turn::read(dir)?;
    let record = turns
        .iter_mut()
        .find(|record| record.question.id == turn && record.state == TurnState::Interrupted)
        .ok_or(BotError::NotInterrupted)?;
    record.state = TurnState::Queued;
    bot_turn::write(dir, &turns)
}

/// What a message that is already answered gives back.
fn answered(reply: &ChatMessage) -> Submitted {
    Submitted::Answered {
        reply: BotReply {
            ok: reply.author != Author::Error,
            text: reply.text.clone(),
        },
    }
}

/// The prompt the engine gets: the turn's note, what the bot recalls about the message, and the conversation
/// before it.
fn engine_prompt(
    bot_dir: &Path,
    settings: &BotSettings,
    text: &str,
    history: &[ChatMessage],
) -> String {
    let note = turn_note::note(
        Local::now().fixed_offset(),
        &settings.name,
        settings.team.as_deref(),
        &[],
    );
    let recalled = bot_recall::recall(bot_dir, text)
        .map(|text| format!("{text}\n\n"))
        .unwrap_or_default();
    format!(
        "{note}\n\n{recalled}{}",
        bot_conversation::prompt(history, &settings.name, text)
    )
}

/// What a turn may read of its conversation: all of it when the turn is protected, and otherwise only what is not
/// marked as protected. The marks decide, not the turn that wrote the message.
fn visible(ledger: &Ledger, plan: &TurnPlan, history: Vec<ChatMessage>) -> Vec<ChatMessage> {
    if plan.confidential {
        return history;
    }
    history
        .into_iter()
        .filter(|message| !ledger.is_marked(&message.id))
        .collect()
}

/// What marks a thread as answering.
fn turn_key(bot: &str, thread: &str) -> String {
    format!("{bot}:{thread}")
}

/// Queues a note in the chat core's conversation of a bot's thread.
pub type CoreDelivery = Box<dyn Fn(&SessionKey, &str) -> Result<(), String> + Send + Sync>;

/// What was said in a conversation of the chat core, as kind (`user` or `assistant`) and text.
pub type CoreSaid = Box<dyn Fn(&str) -> Option<Vec<(String, String)>> + Send + Sync>;

/// Whether a conversation of the chat core whose id begins with the prefix is in a turn.
pub type CoreBusy = Box<dyn Fn(&str) -> bool + Send + Sync>;

/// Takes the conversation, the picture's name and the picture.
pub type CoreImages = Box<dyn Fn(&str, String, lynx_core::chat::PromptImage) + Send + Sync>;

/// What a bot is owed for a thread: a note about something that happened, or the reports of its runs, which are
/// taken when the turn comes.
#[derive(Debug, Clone)]
enum Wake {
    Note(String),
    Reports,
}

fn lock<T>(busy: &Mutex<T>) -> MutexGuard<'_, T> {
    busy.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use tempfile::TempDir;

    use super::super::confidential_ledger;

    fn chat(dir: &TempDir) -> BotChat {
        let bots = dir.path().join("bots");
        let claude = Arc::new(ClaudeCli::new(bots.clone(), dir.path().to_path_buf()));
        BotChat::new(bots, claude)
    }

    struct TwoRepos;

    impl crate::bots::bot_access::RegisteredRepos for TwoRepos {
        fn repos(&self) -> Vec<crate::bots::bot_access::RepoRef> {
            ["api", "web"]
                .map(|name| crate::bots::bot_access::RepoRef {
                    id: name.to_owned(),
                    name: name.to_owned(),
                })
                .into()
        }

        fn folders_of(&self, _repo_id: &str) -> Vec<std::path::PathBuf> {
            Vec::new()
        }
    }

    #[test]
    fn with_every_project_open_there_is_no_grant_to_ask_for() {
        use crate::bots::bot_folder::NewBot;
        let dir = tempfile::tempdir().expect("folder");
        let chat = chat(&dir);
        let bot = |name: &str, provider: &str| {
            bot_folder::create(
                &dir.path().join("bots"),
                NewBot {
                    name: name.to_owned(),
                    provider: provider.to_owned(),
                    model: None,
                    color: "sky".to_owned(),
                    face: None,
                    instructions: "Help.".to_owned(),
                    team: None,
                },
            )
            .expect("bot")
            .id
        };
        let (claude, other) = (bot("Ada", "claude"), bot("Gil", "grok"));
        chat.open_all_projects(Arc::new(TwoRepos));
        chat.attach_core(Box::new(|_, _| Ok(())));
        let ids = |bot: &str| -> Vec<String> {
            let grants = chat.grants(bot).expect("grants");
            grants.into_iter().map(|grant| grant.id).collect()
        };
        assert_eq!(ids(&claude), ["api", "web"]);
        assert!(ids(&other).is_empty());
    }

    /// A source asked for the reports of each session, with none waiting.
    #[derive(Default)]
    struct NoReports {
        asked: Mutex<Vec<String>>,
    }

    impl ReportSource for NoReports {
        fn take(&self, session: &str) -> Option<Reports> {
            self.asked.lock().unwrap().push(session.to_owned());
            None
        }

        fn sent(&self, _reports: &Reports) {}

        fn undelivered(&self, _reports: &Reports) {}
    }

    #[test]
    fn with_the_chat_core_memory_is_filed_from_its_conversation() {
        use crate::bots::bot_folder::NewBot;
        let dir = tempfile::tempdir().expect("folder");
        let bots = dir.path().join("bots");
        let chat = chat(&dir);
        let bot = bot_folder::create(
            &bots,
            NewBot {
                name: "Ada".to_owned(),
                provider: "claude".to_owned(),
                model: None,
                color: "sky".to_owned(),
                face: None,
                instructions: "Help.".to_owned(),
                team: None,
            },
        )
        .expect("bot")
        .id;
        let thread = bot_thread::create(&bots.join(&bot)).expect("thread").id;
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&asked);
        chat.attach_core(Box::new(|_, _| Ok(())));
        chat.attach_core_said(Box::new(move |conversation| {
            seen.lock().unwrap().push(conversation.to_owned());
            // Only the answer: with nothing from the person there is nothing to ask about.
            Some(vec![("assistant".to_owned(), "Done.".to_owned())])
        }));

        assert_eq!(chat.capture(&bot, &thread, 0), Some(1));
        assert_eq!(*asked.lock().unwrap(), [bot_thread::key_of(&bot, &thread)]);
    }

    #[test]
    fn with_the_chat_core_a_wake_goes_to_its_queue() {
        use crate::bots::bot_folder::NewBot;
        let dir = tempfile::tempdir().expect("folder");
        let chat = chat(&dir);
        let bot = bot_folder::create(
            &dir.path().join("bots"),
            NewBot {
                name: "Ada".to_owned(),
                provider: "claude".to_owned(),
                model: None,
                color: "sky".to_owned(),
                face: None,
                instructions: "Be Ada.".to_owned(),
                team: None,
            },
        )
        .expect("bot")
        .id;
        let thread = chat.create_thread(&bot).expect("thread").id;
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&delivered);
        chat.attach_core(Box::new(move |session, note| {
            kept.lock().unwrap().push(format!("{session} {note}"));
            Ok(())
        }));
        let session = SessionKey::thread(&bot, &thread);
        chat.wake(&session, "done");
        chat.run_wakes(&session);
        assert_eq!(
            *delivered.lock().unwrap(),
            [format!("bot:{bot}:{thread} done")]
        );
        let shown = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&shown);
        chat.attach_core_images(Box::new(move |session, name, _| {
            kept.lock().unwrap().push(format!("{session} {name}"));
        }));
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(1, 1)
            .write_to(&mut png, image::ImageFormat::Png)
            .expect("png");
        // No turn of the old engine is running, which is what it asks for.
        chat.publish_image(&bot, &thread, "a/b.png", "image/png", png.get_ref())
            .expect("shown");
        assert_eq!(
            *shown.lock().unwrap(),
            [format!("bot:{bot}:{thread} b.png")]
        );
        assert!(chat.in_core(&SessionKey::of(&bot, "ch-team")));
        assert!(!chat.in_core(&SessionKey::of("nobody", &thread)));
    }

    #[test]
    fn a_bot_woken_for_reports_that_are_not_there_takes_no_turn() {
        let dir = TempDir::new().expect("temp dir");
        let chat = chat(&dir);
        let source = Arc::new(NoReports::default());
        chat.attach_reports(source.clone());

        chat.wake_reports(&SessionKey::of("ada", "t1"));
        chat.run_wakes(&SessionKey::of("ada", "t1"));

        assert_eq!(
            *source.asked.lock().unwrap(),
            vec!["bot:ada:t1".to_owned()],
            "the reports of the thread's runs are asked for once, under its session"
        );
        assert!(
            chat.wakes.lock().unwrap().values().all(VecDeque::is_empty),
            "the trigger is used up, with no turn behind it"
        );
    }

    struct VisionEngine {
        received: Mutex<Vec<(String, String, String)>>,
    }

    impl Engine for VisionEngine {
        fn ask_streaming(
            &self,
            _: &SessionKey,
            prompt: &str,
            _: &mut dyn FnMut(&str),
        ) -> ClaudeAnswer {
            lock(&self.received).push((prompt.to_owned(), String::new(), String::new()));
            ClaudeAnswer {
                ok: true,
                text: "plain".into(),
                stopped: false,
            }
        }

        fn ask_in(&self, _: &Path, _: &str, _: &str) -> ClaudeAnswer {
            image_error("not used")
        }
        fn stop(&self, _: &SessionKey) -> bool {
            false
        }
        fn plan_of(&self, _: &str) -> TurnPlan {
            TurnPlan::open()
        }

        fn ask_image(
            &self,
            _: &SessionKey,
            prompt: &str,
            _: &TurnPlan,
            image: &TurnImage,
            _: &mut dyn FnMut(&str),
        ) -> ClaudeAnswer {
            lock(&self.received).push((
                prompt.to_owned(),
                image.provider.clone(),
                image.data.clone(),
            ));
            ClaudeAnswer {
                ok: true,
                text: "saw image".into(),
                stopped: false,
            }
        }
    }

    #[test]
    fn an_image_only_turn_sends_pixels_to_its_provider_and_keeps_only_a_card_in_history() {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("bots");
        BotFolder::open(&root, "ada").unwrap();
        let engine = Arc::new(VisionEngine {
            received: Mutex::new(Vec::new()),
        });
        let chat = BotChat::new(root, Arc::clone(&engine));
        let thread = chat.threads("ada").unwrap().remove(0).id;
        let png = bot_image::tests::png();
        let image = PreparedImage::new("test.png", bot_image::MIME, png).unwrap();
        chat.queue_image_turn("ada", &thread, "q", "", &image, &mut |_| {})
            .unwrap();
        let saved = chat.history("ada", &thread).unwrap();
        let card = saved[0].image.as_ref().unwrap();
        let data = chat.read_image("ada", &thread, &card.id).unwrap().data;
        let (filename, bytes) = chat.image_for_save("ada", &thread, &card.id).unwrap();
        assert_eq!(filename, "test.png");
        assert_eq!(bytes, bot_image::tests::png());
        assert!(!serde_json::to_string(&saved).unwrap().contains(&data));
        assert_eq!(saved[1].text, "saw image");
        assert_eq!(lock(&engine.received)[0].1, "claude");
        assert_eq!(lock(&engine.received)[0].2, data);

        let other = chat.create_thread("ada").unwrap().id;
        assert!(chat.read_image("ada", &other, &card.id).is_err());
        assert!(chat.image_for_save("ada", &other, &card.id).is_err());
        chat.send_turn("ada", &thread, "later", "Follow up", &mut |_| {})
            .unwrap();
        assert!(
            lock(&engine.received)[1].2.is_empty(),
            "an earlier image is not retransmitted"
        );
    }

    #[test]
    fn a_bot_can_publish_one_image_to_its_active_thread_not_a_protected_one() {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("bots");
        BotFolder::open(&root, "ada").unwrap();
        let engine = Arc::new(VisionEngine {
            received: Mutex::new(Vec::new()),
        });
        let chat = BotChat::new(root, engine);
        let one = chat.threads("ada").unwrap().remove(0).id;
        let two = chat.create_thread("ada").unwrap().id;
        let png = bot_image::tests::png();
        assert!(
            chat.publish_image("ada", &one, "result.png", bot_image::MIME, &png)
                .is_err()
        );
        for thread in [&one, &two] {
            lock(&chat.runs).insert(
                turn_key("ada", thread),
                Run {
                    answering: true,
                    asked: true,
                    current: Some("q".into()),
                    ..Run::default()
                },
            );
        }
        let protected = chat.thread_dir("ada", &two).unwrap();
        let mut ledger = Ledger::default();
        ledger.mark("q");
        confidential_ledger::write(&protected, &ledger).unwrap();
        assert!(
            chat.publish_image("ada", &two, "result.png", bot_image::MIME, &png)
                .is_err()
        );
        let sent = chat
            .publish_image("ada", &one, "result.png", bot_image::MIME, &png)
            .unwrap();
        assert_eq!(sent.author, Author::Bot);
        assert!(
            chat.read_image("ada", &one, &sent.image.unwrap().id)
                .is_ok()
        );
        assert!(
            chat.publish_image("ada", &one, "again.png", bot_image::MIME, &png)
                .is_err()
        );
    }

    #[test]
    fn an_unknown_bot_has_no_history_and_no_folder_is_made() {
        let dir = TempDir::new().expect("a temporary folder");
        let chat = chat(&dir);
        assert!(matches!(
            chat.history("ninguem", "x"),
            Err(BotError::UnknownBot)
        ));
        assert!(!dir.path().join("bots").join("ninguem").exists());
    }

    #[test]
    fn a_message_to_an_unknown_bot_is_refused_and_leaves_nothing_busy() {
        let dir = TempDir::new().expect("a temporary folder");
        let chat = chat(&dir);
        assert!(matches!(
            chat.send_streaming("ninguem", "x", "oi", &mut |_| {}),
            Err(BotError::UnknownBot)
        ));
        assert!(lock(&chat.busy).is_empty());
    }

    #[test]
    fn an_empty_or_long_message_is_refused_before_anything_is_read() {
        let dir = TempDir::new().expect("a temporary folder");
        let chat = chat(&dir);
        assert!(matches!(
            chat.send_streaming("ada", "x", "   ", &mut |_| {}),
            Err(BotError::InvalidMessage)
        ));
        let long = "a".repeat(MAX_MESSAGE + 1);
        assert!(matches!(
            chat.send_streaming("ada", "x", &long, &mut |_| {}),
            Err(BotError::InvalidMessage)
        ));
    }

    #[test]
    fn a_bot_has_a_thread_from_the_start_and_each_thread_keeps_its_own_conversation() {
        let dir = TempDir::new().expect("a temporary folder");
        BotFolder::open(&dir.path().join("bots"), "ada").expect("the folder opens");
        let chat = chat(&dir);

        let first = chat.threads("ada").expect("threads");
        assert_eq!(first.len(), 1, "a chat always has somewhere to write");
        let second = chat.create_thread("ada").expect("a second thread");
        let first_dir = chat.thread_dir("ada", &first[0].id).expect("dir");
        chat.record(&first_dir, &[ChatMessage::new(Author::User, "só aqui")])
            .expect("recorded");

        assert_eq!(chat.history("ada", &first[0].id).expect("history").len(), 1);
        assert!(chat.history("ada", &second.id).expect("history").is_empty());
        assert!(matches!(
            chat.history("ada", "../../etc"),
            Err(BotError::UnknownThread)
        ));
    }

    #[test]
    fn a_bot_answering_in_the_chat_core_is_not_deleted_nor_the_thread_it_answers_in() {
        let dir = TempDir::new().expect("a temporary folder");
        BotFolder::open(&dir.path().join("bots"), "ada").expect("the folder opens");
        let chat = chat(&dir);
        let one = chat.threads("ada").expect("threads")[0].id.clone();
        let two = chat.create_thread("ada").expect("a second thread").id;
        let answering = bot_thread::key_of("ada", &two);
        chat.attach_core_busy(Box::new(move |prefix| answering.starts_with(prefix)));

        assert!(matches!(chat.delete("ada"), Err(BotError::Busy)));
        assert!(matches!(
            chat.delete_thread("ada", &two),
            Err(BotError::Busy)
        ));
        chat.delete_thread("ada", &one).expect("the idle one goes");
    }

    #[test]
    fn only_the_thread_that_answers_is_kept_from_deletion_and_a_run_finds_its_thread() {
        let dir = TempDir::new().expect("a temporary folder");
        BotFolder::open(&dir.path().join("bots"), "ada").expect("the folder opens");
        let chat = chat(&dir);
        let one = chat.threads("ada").expect("threads")[0].id.clone();
        let two = chat.create_thread("ada").expect("a second thread").id;

        lock(&chat.busy).insert(turn_key("ada", &two));
        assert!(matches!(
            chat.delete_thread("ada", &two),
            Err(BotError::Busy)
        ));
        chat.delete_thread("ada", &one)
            .expect("the other thread is free to go");
        lock(&chat.busy).remove(&turn_key("ada", &two));

        assert_eq!(
            chat.thread_for(&SessionKey::of("ada", &two))
                .expect("its own"),
            two
        );
        assert_eq!(
            chat.thread_for(&SessionKey::of("ada", "ch-dev"))
                .expect("a channel's run"),
            two,
            "a run that came from a channel uses the most recent thread"
        );
        assert_eq!(
            chat.thread_for(&SessionKey::of("ada", &one))
                .expect("a thread that is gone"),
            two
        );
    }

    #[test]
    fn two_threads_of_a_bot_can_answer_at_once_and_each_is_marked() {
        let dir = TempDir::new().expect("a temporary folder");
        BotFolder::open(&dir.path().join("bots"), "ada").expect("the folder opens");
        let chat = chat(&dir);
        let one = chat.threads("ada").expect("threads")[0].id.clone();
        let two = chat.create_thread("ada").expect("a second thread").id;

        let (_, first) = chat.begin("ada", &one).expect("the first thread starts");
        let second = chat.begin("ada", &two);
        assert!(
            second.is_ok(),
            "another thread of the same bot is not kept waiting"
        );
        assert!(
            matches!(chat.begin("ada", &one), Err(BotError::Busy)),
            "the same thread is"
        );
        assert!(
            matches!(chat.delete("ada"), Err(BotError::Busy)),
            "the bot cannot go while any answers"
        );

        drop(first);
        drop(second);
        assert!(lock(&chat.busy).is_empty());
    }

    /// An engine that answers in order. It can hold an answer in the middle until the test lets it go, and it
    /// can refuse a stop the way the CLI does before it has registered its answer.
    #[derive(Default)]
    struct FakeEngine {
        /// The message of each answer asked, in order.
        asked: Mutex<Vec<String>>,
        /// The answers to give, in order. Once they run out, a plain one.
        answers: Mutex<VecDeque<ClaudeAnswer>>,
        /// Holds the next answer: it tells the test when it starts, and waits for the test to release it.
        hold: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
        /// Set by `stop` while an answer is written. Each answer starts with it clear, as the CLI's flag does.
        stopped: AtomicBool,
        /// Makes `stop` report nothing running, as the CLI does before it registers an answer.
        refuse_stop: AtomicBool,
        /// The plan a bot's turn runs with, as the engine says it now.
        plan: Mutex<TurnPlan>,
        /// Each turn's plan as it ran, with the thread's marks as they were on disk when the engine was asked.
        planned: Mutex<Vec<(TurnPlan, Option<Ledger>)>>,
        /// The thread's folder, so each run can read its marks.
        ledger_dir: Mutex<Option<PathBuf>>,
        /// The messages memory capture asked about.
        captured: Mutex<Vec<String>>,
    }

    impl Engine for FakeEngine {
        fn ask_streaming(
            &self,
            _session: &SessionKey,
            message: &str,
            on_text: &mut dyn FnMut(&str),
        ) -> ClaudeAnswer {
            self.stopped.store(false, Ordering::SeqCst);
            self.asked.lock().expect("asked").push(message.to_owned());
            let held = self.hold.lock().expect("hold").take();
            if let Some((started, release)) = held {
                started.send(()).expect("the test listens");
                release.recv().expect("the test releases it");
            }
            on_text("pedaço");
            if self.stopped.load(Ordering::SeqCst) {
                return ClaudeAnswer {
                    ok: true,
                    text: "em parte".to_owned(),
                    stopped: true,
                };
            }
            self.answers
                .lock()
                .expect("answers")
                .pop_front()
                .unwrap_or(ClaudeAnswer {
                    ok: true,
                    text: "olá".to_owned(),
                    stopped: false,
                })
        }

        fn ask_in(&self, _dir: &Path, _instructions: &str, message: &str) -> ClaudeAnswer {
            self.captured
                .lock()
                .expect("captured")
                .push(message.to_owned());
            ClaudeAnswer {
                ok: false,
                text: String::new(),
                stopped: false,
            }
        }

        fn plan_of(&self, _bot: &str) -> TurnPlan {
            self.plan.lock().expect("plan").clone()
        }

        fn ask_planned(
            &self,
            session: &SessionKey,
            message: &str,
            plan: &TurnPlan,
            on_text: &mut dyn FnMut(&str),
        ) -> ClaudeAnswer {
            let marks = self
                .ledger_dir
                .lock()
                .expect("the folder")
                .as_ref()
                .and_then(|dir| confidential_ledger::read(dir).ok());
            self.planned
                .lock()
                .expect("planned")
                .push((plan.clone(), marks));
            self.ask_streaming(session, message, on_text)
        }

        fn stop(&self, _session: &SessionKey) -> bool {
            if self.refuse_stop.load(Ordering::SeqCst) {
                return false;
            }
            self.stopped.store(true, Ordering::SeqCst);
            true
        }
    }

    /// A chat with one bot and its first thread, and the engine it answers with.
    fn engine_chat(dir: &TempDir) -> (Arc<BotChat>, Arc<FakeEngine>, String) {
        let bots = dir.path().join("bots");
        BotFolder::open(&bots, "ada").expect("the folder opens");
        let engine = Arc::new(FakeEngine::default());
        let chat = Arc::new(BotChat::new(bots, Arc::clone(&engine)));
        let thread = chat.threads("ada").expect("threads").remove(0).id;
        (chat, engine, thread)
    }

    /// Starts an answer to `text` in `thread` and holds it in the engine. Returns the release and the answer's
    /// thread, which finishes with the answer and whatever is queued behind it.
    fn hold_answer(
        chat: &Arc<BotChat>,
        engine: &FakeEngine,
        thread: &str,
        turn: &str,
        text: &str,
    ) -> (
        mpsc::Sender<()>,
        std::thread::JoinHandle<Result<BotReply, BotError>>,
    ) {
        let (started, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        *engine.hold.lock().expect("hold") = Some((started, release_rx));
        let holder = Arc::clone(chat);
        let (thread, turn, text) = (thread.to_owned(), turn.to_owned(), text.to_owned());
        let sent =
            std::thread::spawn(move || holder.send_turn("ada", &thread, &turn, &text, &mut |_| {}));
        started_rx.recv().expect("the answer started");
        (release_tx, sent)
    }

    /// Writes what a crash leaves in a thread: its conversation and its unfinished turns.
    fn left_behind(chat: &BotChat, thread: &str, messages: &[ChatMessage], turns: &[TurnRecord]) {
        let dir = chat.thread_dir("ada", thread).expect("the thread exists");
        bot_conversation::write(&dir, messages).expect("written");
        bot_turn::write(&dir, turns).expect("written");
    }

    fn running(question: &ChatMessage) -> TurnRecord {
        TurnRecord {
            question: question.clone(),
            state: TurnState::Running,
        }
    }

    fn queued(question: &ChatMessage) -> TurnRecord {
        TurnRecord {
            question: question.clone(),
            state: TurnState::Queued,
        }
    }

    fn turns_of(chat: &BotChat, thread: &str) -> Vec<TurnRecord> {
        let dir = chat.thread_dir("ada", thread).expect("the thread exists");
        bot_turn::read(&dir).expect("the turns read")
    }

    fn conversation(chat: &BotChat, thread: &str) -> Vec<ChatMessage> {
        chat.history("ada", thread).expect("the history reads")
    }

    fn request_for(chat: &BotChat, thread: &str) -> ChatMessage {
        let session = SessionKey::thread("ada", thread);
        match chat
            .request_access(
                &session,
                AccessRequest::default(),
                "May I read this project?",
            )
            .expect("request recorded")
        {
            RequestOutcome::Asked(message, _) => *message,
            RequestOutcome::AlreadyAsked => panic!("expected a new request"),
        }
    }

    #[test]
    fn a_nonblocking_access_request_is_durable_but_not_shown_or_resolved_until_its_reply() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let (release, sent) = hold_answer(&chat, &engine, &thread, "turn-1", "Review this");
        let card = request_for(&chat, &thread);
        let reply = bot_turn::reply_id("turn-1");
        assert!(request_follows(&card, &reply));
        let persisted = chat.thread_dir("ada", &thread).expect("thread folder");
        assert!(
            bot_conversation::read(&persisted)
                .expect("read")
                .contains(&card)
        );
        assert_eq!(conversation(&chat, &thread).len(), 1);
        assert!(matches!(
            chat.resolve_request("ada", &thread, &card.id, AccessState::Approved, |_| {
                panic!("must not apply a request still hidden")
            }),
            Err::<(), _>(BotError::Busy)
        ));

        release.send(()).expect("release the reply");
        sent.join().expect("joined").expect("answered");
        let shown = conversation(&chat, &thread);
        assert_eq!(
            shown
                .iter()
                .map(|message| message.id.as_str())
                .collect::<Vec<_>>(),
            vec!["turn-1", reply.as_str(), card.id.as_str()]
        );

        let (release, sent) = hold_answer(&chat, &engine, &thread, "turn-2", "Check this too");
        assert!(conversation(&chat, &thread).contains(&card));
        chat.resolve_request("ada", &thread, &card.id, AccessState::Approved, |_| Ok(()))
            .expect("a different run does not re-hide or block the earlier card");
        assert!(matches!(
            chat.resolve_request("ada", &thread, &card.id, AccessState::Denied, |_| Ok(())),
            Err(BotError::UnknownRequest)
        ));
        release.send(()).expect("release the next reply");
        sent.join().expect("joined").expect("answered");
    }

    #[test]
    fn restarting_does_not_publish_a_request_from_an_unfinished_reply() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, _engine, thread) = engine_chat(&dir);
        let question = ChatMessage::with_id("cut-short", Author::User, "Review the project");
        let card =
            ChatMessage::new(Author::Bot, "May I read the project?").requesting(AccessRequest {
                after_reply: Some(bot_turn::reply_id(&question.id)),
                ..AccessRequest::default()
            });
        left_behind(
            &chat,
            &thread,
            &[question.clone(), card.clone()],
            &[running(&question)],
        );

        // A stale renderer cannot bypass the durable check even before startup cleanup.
        assert!(matches!(
            chat.resolve_request("ada", &thread, &card.id, AccessState::Approved, |_| {
                panic!("a request without a completed reply must not apply");
            }),
            Err::<(), _>(BotError::UnknownRequest)
        ));
        chat.recover();

        let page = chat
            .history_page("ada", &thread, None, None, None, 1)
            .expect("history after reopening");
        assert_eq!(page.messages.as_slice(), std::slice::from_ref(&question));
        assert!(page.pending_requests.is_empty());
        assert_eq!(
            conversation(&chat, &thread).as_slice(),
            std::slice::from_ref(&question)
        );
        assert!(matches!(
            chat.resolve_request("ada", &thread, &card.id, AccessState::Approved, |_| {
                panic!("an interrupted request must never apply");
            }),
            Err::<(), _>(BotError::UnknownRequest)
        ));

        // A deliberate retry reuses the reply ID, but not the interrupted attempt's request.
        chat.retry("ada", &thread, &question.id, &mut |_| {})
            .expect("retry");
        assert_eq!(conversation(&chat, &thread).len(), 2);
        assert!(
            conversation(&chat, &thread)
                .iter()
                .all(|item| item.request.is_none())
        );
        assert_ne!(request_for(&chat, &thread).id, card.id);
    }

    #[test]
    fn a_wake_saves_its_reply_before_the_requests_it_makes() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let (started, started_rx) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        *engine.hold.lock().expect("hold") = Some((started, release_rx));
        let waking = Arc::clone(&chat);
        let wake_thread = thread.clone();
        let answer =
            std::thread::spawn(move || waking.resume("ada", &wake_thread, "Wake", &mut |_| {}));
        started_rx.recv().expect("wake started");
        let first = request_for(&chat, &thread);
        let session = SessionKey::thread("ada", &thread);
        let RequestOutcome::Asked(second, _) = chat
            .request_access(
                &session,
                AccessRequest {
                    items: vec!["Another project".into()],
                    ..AccessRequest::default()
                },
                "May I also read this other project?",
            )
            .expect("second request")
        else {
            panic!("expected another request");
        };
        assert!(conversation(&chat, &thread).is_empty());

        release.send(()).expect("release the wake");
        let reply = answer.join().expect("joined").expect("answered");
        assert!(request_follows(&first, &reply.id));
        assert!(request_follows(&second, &reply.id));
        assert_eq!(conversation(&chat, &thread), vec![reply, first, *second]);
    }

    #[test]
    fn a_turn_sent_again_after_its_answer_gives_that_answer_back_and_asks_nothing() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let first = chat
            .send_turn("ada", &thread, "turno-1", "Oi", &mut |_| {})
            .expect("answered");
        let again = chat
            .send_turn("ada", &thread, "turno-1", "Oi", &mut |_| {})
            .expect("given back");
        assert_eq!(again, first);
        assert_eq!(engine.asked.lock().expect("asked").len(), 1);
        assert_eq!(conversation(&chat, &thread).len(), 2);
        assert!(turns_of(&chat, &thread).is_empty());
    }

    #[test]
    fn a_stopped_answer_is_kept_as_written_and_its_turn_is_done() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let (release, sent) =
            hold_answer(&chat, &engine, &thread, "turno-1", "Conte uma história.");

        assert!(chat.stop("ada", &thread));
        release.send(()).expect("released");

        let reply = sent.join().expect("no panic").expect("sent");
        assert_eq!(reply.text, "em parte");
        let messages = conversation(&chat, &thread);
        assert_eq!(messages.len(), 2);
        assert!(messages[1].stopped, "the answer says it was stopped");
        assert!(turns_of(&chat, &thread).is_empty());
    }

    #[test]
    fn a_failed_answer_is_kept_as_an_error_and_is_not_run_again_on_its_own() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        engine
            .answers
            .lock()
            .expect("answers")
            .push_back(ClaudeAnswer {
                ok: false,
                text: "o motor falhou".to_owned(),
                stopped: false,
            });

        let reply = chat
            .send_streaming("ada", &thread, "Oi", &mut |_| {})
            .expect("the send completes");

        assert!(!reply.ok);
        let messages = conversation(&chat, &thread);
        assert_eq!(messages[1].author, Author::Error);
        assert!(turns_of(&chat, &thread).is_empty());
        let turn = messages[0].id.clone();
        assert!(matches!(
            chat.retry("ada", &thread, &turn, &mut |_| {}),
            Err(BotError::NotInterrupted)
        ));
        let again = chat
            .send_turn("ada", &thread, &turn, "Oi", &mut |_| {})
            .expect("given back");
        assert_eq!(again.text, "o motor falhou");
        assert_eq!(engine.asked.lock().expect("asked").len(), 1);
    }

    #[test]
    fn a_turn_sent_again_while_it_answers_is_refused_and_adds_no_message() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let (release, sent) = hold_answer(&chat, &engine, &thread, "turno-1", "Oi");

        assert!(matches!(
            chat.send_turn("ada", &thread, "turno-1", "Oi", &mut |_| {}),
            Err(BotError::Busy)
        ));
        assert!(matches!(
            chat.send_streaming("ada", &thread, "Outra", &mut |_| {}),
            Err(BotError::Busy)
        ));
        release.send(()).expect("released");

        sent.join().expect("no panic").expect("answered");
        assert_eq!(conversation(&chat, &thread).len(), 2);
        assert_eq!(engine.asked.lock().expect("asked").len(), 1);
    }

    #[test]
    fn a_turn_cut_short_by_a_crash_is_interrupted_at_start_and_is_not_asked_again() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let question = ChatMessage::with_id("turno-1", Author::User, "Quero um roteiro.");
        left_behind(
            &chat,
            &thread,
            std::slice::from_ref(&question),
            &[running(&question)],
        );

        chat.recover();

        assert_eq!(
            turns_of(&chat, &thread),
            vec![TurnRecord {
                question: question.clone(),
                state: TurnState::Interrupted,
            }]
        );
        assert!(matches!(
            chat.send_turn("ada", &thread, "turno-1", "Quero um roteiro.", &mut |_| {}),
            Err(BotError::TurnInterrupted)
        ));
        assert!(
            engine.asked.lock().expect("asked").is_empty(),
            "nothing is sent again on its own"
        );
    }

    #[test]
    fn retry_runs_an_interrupted_turn_once_under_its_own_message() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let earlier = ChatMessage::with_id("turno-0", Author::User, "Oi.");
        let earlier_answer =
            ChatMessage::with_id(&bot_turn::reply_id("turno-0"), Author::Bot, "Olá!");
        let question = ChatMessage::with_id("turno-1", Author::User, "Quero um roteiro.");
        left_behind(
            &chat,
            &thread,
            &[earlier, earlier_answer, question.clone()],
            &[running(&question)],
        );
        chat.recover();

        let Submitted::Answered { reply } = chat
            .retry("ada", &thread, "turno-1", &mut |_| {})
            .expect("retried")
        else {
            panic!("a free thread answers the retry at once");
        };

        assert!(reply.ok);
        let asked = engine.asked.lock().expect("asked").clone();
        assert_eq!(asked.len(), 1);
        assert_eq!(
            asked[0].matches("Quero um roteiro.").count(),
            1,
            "the message is asked once"
        );
        let ids: Vec<String> = conversation(&chat, &thread)
            .into_iter()
            .map(|message| message.id)
            .collect();
        assert_eq!(
            ids,
            ["turno-0", "turno-0-reply", "turno-1", "turno-1-reply"]
        );
        assert!(turns_of(&chat, &thread).is_empty());
        assert!(matches!(
            chat.retry("ada", &thread, "turno-1", &mut |_| {}),
            Err(BotError::NotInterrupted)
        ));
    }

    #[test]
    fn a_turn_whose_answer_was_written_before_a_crash_is_done_and_not_asked_again() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let question = ChatMessage::with_id("turno-1", Author::User, "Oi");
        let answer = ChatMessage::with_id(&bot_turn::reply_id("turno-1"), Author::Bot, "Olá");
        left_behind(
            &chat,
            &thread,
            &[question.clone(), answer],
            &[running(&question)],
        );

        chat.recover();

        assert!(turns_of(&chat, &thread).is_empty());
        let again = chat
            .send_turn("ada", &thread, "turno-1", "Oi", &mut |_| {})
            .expect("given back");
        assert_eq!(again.text, "Olá");
        assert_eq!(conversation(&chat, &thread).len(), 2);
        assert!(engine.asked.lock().expect("asked").is_empty());
    }

    #[test]
    fn a_message_lost_by_a_crash_after_its_turn_was_recorded_is_put_back() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, _engine, thread) = engine_chat(&dir);
        let question = ChatMessage::with_id("turno-1", Author::User, "Oi");
        left_behind(&chat, &thread, &[], &[running(&question)]);

        chat.recover();

        assert_eq!(conversation(&chat, &thread), vec![question.clone()]);
        assert_eq!(
            turns_of(&chat, &thread),
            vec![TurnRecord {
                question,
                state: TurnState::Interrupted,
            }]
        );
    }

    #[test]
    fn a_turn_left_running_is_settled_before_the_next_message_and_that_message_is_its_own_turn() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let question = ChatMessage::with_id("turno-1", Author::User, "Oi");
        left_behind(
            &chat,
            &thread,
            std::slice::from_ref(&question),
            &[running(&question)],
        );

        chat.send_streaming("ada", &thread, "Outra coisa", &mut |_| {})
            .expect("answered");

        assert_eq!(
            turns_of(&chat, &thread),
            vec![TurnRecord {
                question,
                state: TurnState::Interrupted,
            }]
        );
        let asked = engine.asked.lock().expect("asked").clone();
        assert_eq!(asked.len(), 1, "only the new message is asked");
        assert!(
            asked[0].contains("Pessoa: Oi"),
            "the cut message is history"
        );
        assert!(asked[0].ends_with("Outra coisa"));
        assert_eq!(conversation(&chat, &thread).len(), 3);
    }

    #[test]
    fn queued_messages_are_answered_in_order_after_the_answer_that_holds_the_thread() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let (release, sent) = hold_answer(&chat, &engine, &thread, "turno-1", "Primeira");

        let second = chat
            .queue_turn("ada", &thread, "turno-2", "Segunda", &mut |_| {})
            .expect("queued");
        let third = chat
            .queue_turn("ada", &thread, "turno-3", "Terceira", &mut |_| {})
            .expect("queued");
        assert_eq!(second, Submitted::Queued);
        assert_eq!(third, Submitted::Queued);
        assert_eq!(
            turns_of(&chat, &thread).len(),
            3,
            "the first runs, the others wait"
        );
        assert_eq!(
            conversation(&chat, &thread).len(),
            1,
            "queued ones are not in the conversation yet"
        );

        release.send(()).expect("released");
        sent.join().expect("no panic").expect("answered");

        let asked = engine.asked.lock().expect("asked").clone();
        assert_eq!(asked.len(), 3);
        assert!(asked[0].ends_with("Primeira"));
        assert!(asked[1].ends_with("Segunda"));
        assert!(asked[2].ends_with("Terceira"));
        let ids: Vec<String> = conversation(&chat, &thread)
            .into_iter()
            .map(|message| message.id)
            .collect();
        assert_eq!(
            ids,
            [
                "turno-1",
                "turno-1-reply",
                "turno-2",
                "turno-2-reply",
                "turno-3",
                "turno-3-reply"
            ]
        );
        assert!(turns_of(&chat, &thread).is_empty());
    }

    #[test]
    fn a_queued_message_can_be_cancelled_before_it_starts() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let (release, sent) = hold_answer(&chat, &engine, &thread, "turno-1", "Primeira");
        chat.queue_turn("ada", &thread, "turno-2", "Segunda", &mut |_| {})
            .expect("queued");

        chat.cancel("ada", &thread, "turno-2").expect("cancelled");
        assert!(matches!(
            chat.cancel("ada", &thread, "turno-2"),
            Err(BotError::NotQueued)
        ));
        release.send(()).expect("released");

        sent.join().expect("no panic").expect("answered");
        assert_eq!(
            engine.asked.lock().expect("asked").len(),
            1,
            "the cancelled message is never asked"
        );
        assert_eq!(
            conversation(&chat, &thread).len(),
            2,
            "nothing of it was kept"
        );
        assert!(turns_of(&chat, &thread).is_empty());
    }

    #[test]
    fn cancel_is_refused_once_the_message_has_started() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let (release, sent) = hold_answer(&chat, &engine, &thread, "turno-1", "Primeira");
        chat.queue_turn("ada", &thread, "turno-2", "Segunda", &mut |_| {})
            .expect("queued");
        // The second message starts once the first is released: hold it too.
        let (started, started_rx) = mpsc::channel();
        let (second_release, second_release_rx) = mpsc::channel();
        *engine.hold.lock().expect("hold") = Some((started, second_release_rx));

        release.send(()).expect("released");
        started_rx.recv().expect("the second message started");

        assert!(matches!(
            chat.cancel("ada", &thread, "turno-2"),
            Err(BotError::NotQueued)
        ));
        second_release.send(()).expect("released");
        sent.join().expect("no panic").expect("answered");
        assert_eq!(engine.asked.lock().expect("asked").len(), 2);
        assert_eq!(conversation(&chat, &thread).len(), 4);
    }

    #[test]
    fn stop_keeps_the_partial_answer_and_the_queue_goes_on() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let (release, sent) =
            hold_answer(&chat, &engine, &thread, "turno-1", "Conte uma história.");
        chat.queue_turn("ada", &thread, "turno-2", "Oi", &mut |_| {})
            .expect("queued");

        assert!(chat.stop("ada", &thread));
        release.send(()).expect("released");
        sent.join().expect("no panic").expect("answered");

        let messages = conversation(&chat, &thread);
        assert_eq!(messages[1].text, "em parte", "what was written stays");
        assert!(messages[1].stopped);
        assert_eq!(messages[3].text, "olá");
        assert!(
            !messages[3].stopped,
            "the stop did not reach the next answer"
        );
        assert!(turns_of(&chat, &thread).is_empty());
    }

    #[test]
    fn a_stop_the_cli_missed_is_sent_again_on_its_first_piece() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        engine.refuse_stop.store(true, Ordering::SeqCst);
        let (release, sent) =
            hold_answer(&chat, &engine, &thread, "turno-1", "Conte uma história.");

        assert!(chat.stop("ada", &thread), "an answer is being written");
        engine.refuse_stop.store(false, Ordering::SeqCst);
        release.send(()).expect("released");

        sent.join().expect("no panic").expect("answered");
        assert!(conversation(&chat, &thread)[1].stopped);
    }

    /// Points the fake engine at the thread's folder, so each run reads the marks on disk as it starts.
    fn watch_marks(chat: &BotChat, engine: &FakeEngine, thread: &str) -> PathBuf {
        let dir = chat.thread_dir("ada", thread).expect("the thread's folder");
        *engine.ledger_dir.lock().expect("the folder") = Some(dir.clone());
        dir
    }

    fn said(text: &str) -> ClaudeAnswer {
        ClaudeAnswer {
            ok: true,
            text: text.to_owned(),
            stopped: false,
        }
    }

    #[test]
    fn a_turn_is_planned_and_marked_on_disk_before_the_engine_runs() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let folder = watch_marks(&chat, &engine, &thread);
        *engine.plan.lock().expect("plan") = TurnPlan::sealed();
        engine
            .answers
            .lock()
            .expect("answers")
            .push_back(said("CONFIDENCIAL-42"));

        chat.send_turn("ada", &thread, "turno-1", "pergunta", &mut |_| {})
            .expect("answered");

        let planned = engine.planned.lock().expect("planned");
        assert_eq!(planned.len(), 1);
        assert!(planned[0].0.confidential, "the run is protected");
        let at_engine = planned[0].1.as_ref().expect("the marks were readable");
        assert!(
            at_engine.is_marked("turno-1"),
            "the question is marked before the engine runs"
        );
        assert_eq!(at_engine.plan_of("turno-1"), Some(&TurnPlan::sealed()));
        let after = confidential_ledger::read(&folder).expect("readable");
        assert!(
            after.is_marked(&bot_turn::reply_id("turno-1")),
            "the reply is marked"
        );
        assert!(
            after.plan_of("turno-1").is_none(),
            "the plan is forgotten once the answer is in"
        );
        let history = chat.history("ada", &thread).expect("history");
        assert!(
            history
                .iter()
                .any(|message| message.text == "CONFIDENCIAL-42"),
            "the person still reads it in its own conversation"
        );
    }

    #[test]
    fn old_private_messages_are_not_passed_to_an_open_turn() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        *engine.plan.lock().expect("plan") = TurnPlan::sealed();
        engine
            .answers
            .lock()
            .expect("answers")
            .push_back(said("CONFIDENCIAL-42"));
        chat.send_turn("ada", &thread, "turno-1", "consulte o contato", &mut |_| {})
            .expect("answered");

        // The grant is gone: the next turn is open, and must not read what the protected one marked.
        *engine.plan.lock().expect("plan") = TurnPlan::open();
        chat.send_turn("ada", &thread, "turno-2", "e agora, tudo bem?", &mut |_| {})
            .expect("answered");

        let asked = engine.asked.lock().expect("asked");
        let open_prompt = asked.last().expect("the second turn was asked");
        assert!(open_prompt.contains("e agora, tudo bem?"));
        assert!(
            !open_prompt.contains("CONFIDENCIAL-42"),
            "an open turn never reads a protected reply"
        );
        assert!(
            !open_prompt.contains("consulte o contato"),
            "nor the question that asked for it"
        );
    }

    #[test]
    fn a_protected_turn_reads_what_was_marked_protected_before_it() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        *engine.plan.lock().expect("plan") = TurnPlan::sealed();
        engine
            .answers
            .lock()
            .expect("answers")
            .push_back(said("CONFIDENCIAL-42"));
        chat.send_turn("ada", &thread, "turno-1", "consulte", &mut |_| {})
            .expect("answered");

        chat.send_turn("ada", &thread, "turno-2", "e agora?", &mut |_| {})
            .expect("answered");

        let asked = engine.asked.lock().expect("asked");
        assert!(asked.last().expect("asked").contains("CONFIDENCIAL-42"));
    }

    #[test]
    fn a_conversation_written_before_marks_existed_is_open() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let folder = chat
            .thread_dir("ada", &thread)
            .expect("the thread's folder");
        chat.record(&folder, &[ChatMessage::new(Author::User, "antiga")])
            .expect("recorded");

        assert!(
            !chat
                .thread_is_confidential("ada", &thread)
                .expect("readable")
        );
        chat.send_turn("ada", &thread, "turno-1", "nova", &mut |_| {})
            .expect("answered");
        assert!(engine.asked.lock().expect("asked")[0].contains("antiga"));
    }

    #[test]
    fn a_marked_queued_turn_cannot_become_open_after_losing_its_plan() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, _, thread) = engine_chat(&dir);
        let folder = chat.thread_dir("ada", &thread).expect("thread");
        for message in ["old-question".to_owned(), bot_turn::reply_id("old-reply")] {
            let mut ledger = confidential_ledger::read(&folder).expect("ledger");
            ledger.mark(&message);
            confidential_ledger::write(&folder, &ledger).expect("mark");
        }

        for turn in ["old-question", "old-reply"] {
            let (plan, ledger) = chat.plan_for_turn("ada", &folder, turn).expect("plan");
            assert_eq!(plan, TurnPlan::sealed());
            assert!(ledger.is_marked(turn));
            assert!(ledger.is_marked(&bot_turn::reply_id(turn)));
        }
    }

    #[test]
    fn a_thread_with_protected_content_is_confidential_for_branch_and_export() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        chat.send_turn("ada", &thread, "turno-1", "aberta", &mut |_| {})
            .expect("answered");
        assert!(
            !chat
                .thread_is_confidential("ada", &thread)
                .expect("readable")
        );

        *engine.plan.lock().expect("plan") = TurnPlan::sealed();
        chat.send_turn("ada", &thread, "turno-2", "protegida", &mut |_| {})
            .expect("answered");
        assert!(
            chat.thread_is_confidential("ada", &thread)
                .expect("readable")
        );
    }

    #[test]
    fn memory_capture_files_nothing_a_protected_turn_wrote() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        *engine.plan.lock().expect("plan") = TurnPlan::sealed();
        engine
            .answers
            .lock()
            .expect("answers")
            .push_back(said("CONFIDENCIAL-42"));
        chat.send_turn("ada", &thread, "turno-1", "SEGREDO-PERGUNTA", &mut |_| {})
            .expect("answered");
        *engine.plan.lock().expect("plan") = TurnPlan::open();
        chat.send_turn("ada", &thread, "turno-2", "pergunta aberta", &mut |_| {})
            .expect("answered");

        chat.capture("ada", &thread, 0);

        let captured = engine.captured.lock().expect("captured");
        assert_eq!(captured.len(), 1, "one capture was asked");
        assert!(captured[0].contains("pergunta aberta"));
        assert!(
            !captured[0].contains("CONFIDENCIAL-42"),
            "the protected reply is not filed"
        );
        assert!(
            !captured[0].contains("SEGREDO-PERGUNTA"),
            "nor the protected question"
        );
    }

    #[test]
    fn a_failed_or_stopped_answer_of_a_protected_turn_is_marked_too() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let folder = watch_marks(&chat, &engine, &thread);
        *engine.plan.lock().expect("plan") = TurnPlan::sealed();
        engine
            .answers
            .lock()
            .expect("answers")
            .push_back(ClaudeAnswer {
                ok: false,
                text: "falhou".to_owned(),
                stopped: false,
            });
        engine
            .answers
            .lock()
            .expect("answers")
            .push_back(ClaudeAnswer {
                ok: true,
                text: "em parte".to_owned(),
                stopped: true,
            });

        chat.send_turn("ada", &thread, "turno-1", "x", &mut |_| {})
            .expect("answered");
        chat.send_turn("ada", &thread, "turno-2", "y", &mut |_| {})
            .expect("answered");

        let ledger = confidential_ledger::read(&folder).expect("readable");
        assert!(
            ledger.is_marked(&bot_turn::reply_id("turno-1")),
            "a failed answer is marked"
        );
        assert!(
            ledger.is_marked(&bot_turn::reply_id("turno-2")),
            "a stopped answer is marked"
        );
        let history = chat.history("ada", &thread).expect("history");
        assert!(
            history
                .iter()
                .any(|m| m.author == Author::Error && m.text == "falhou")
        );
        assert!(history.iter().any(|m| m.stopped && m.text == "em parte"));
    }

    #[test]
    fn a_queued_private_turn_never_becomes_open() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let folder = watch_marks(&chat, &engine, &thread);
        *engine.plan.lock().expect("plan") = TurnPlan::sealed();
        let (release, first) = hold_answer(&chat, &engine, &thread, "turno-1", "primeira");

        let queued = chat
            .queue_turn("ada", &thread, "turno-2", "segunda", &mut |_| {})
            .expect("queued");
        assert!(matches!(queued, Submitted::Queued));
        // The grant is removed while the second turn waits: its plan is narrowed, and never widened.
        *engine.plan.lock().expect("plan") = TurnPlan::open();
        release.send(()).expect("released");
        first
            .join()
            .expect("the first turn ends")
            .expect("answered");

        let planned = engine.planned.lock().expect("planned");
        assert_eq!(planned.len(), 2);
        assert!(planned[1].0.confidential, "the queued turn stays protected");
        let marks = planned[1].1.as_ref().expect("readable");
        assert!(marks.is_marked("turno-2"));
        assert!(
            !confidential_ledger::read(&folder)
                .expect("readable")
                .is_marked("nada")
        );
    }

    #[test]
    fn a_cancelled_queued_turn_leaves_no_plan_and_no_mark() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let folder = watch_marks(&chat, &engine, &thread);
        *engine.plan.lock().expect("plan") = TurnPlan::sealed();
        let (release, first) = hold_answer(&chat, &engine, &thread, "turno-1", "primeira");
        chat.queue_turn("ada", &thread, "turno-2", "segunda", &mut |_| {})
            .expect("queued");

        chat.cancel("ada", &thread, "turno-2").expect("cancelled");
        release.send(()).expect("released");
        first
            .join()
            .expect("the first turn ends")
            .expect("answered");

        let ledger = confidential_ledger::read(&folder).expect("readable");
        assert!(!ledger.is_marked("turno-2"));
        assert!(ledger.plan_of("turno-2").is_none());
    }

    #[test]
    fn a_protected_turn_interrupted_by_a_restart_keeps_its_plan_and_runs_protected_again() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let folder = watch_marks(&chat, &engine, &thread);
        *engine.plan.lock().expect("plan") = TurnPlan::sealed();
        let question = ChatMessage::with_id("turno-1", Author::User, "pergunta");
        chat.admit_plan("ada", &folder, "turno-1").expect("planned");
        left_behind(
            &chat,
            &thread,
            std::slice::from_ref(&question),
            &[running(&question)],
        );

        // A new app starts: the running turn is interrupted, and its plan and mark survive the start.
        let restarted = BotChat::new(dir.path().join("bots"), Arc::clone(&engine));
        restarted.recover();
        let ledger = confidential_ledger::read(&folder).expect("readable");
        assert!(ledger.is_marked("turno-1"));
        assert_eq!(ledger.plan_of("turno-1"), Some(&TurnPlan::sealed()));
        let turns = bot_turn::read(&folder).expect("turns");
        assert!(matches!(turns[0].state, TurnState::Interrupted));

        restarted
            .retry("ada", &thread, "turno-1", &mut |_| {})
            .expect("retried");

        let planned = engine.planned.lock().expect("planned");
        assert_eq!(planned.len(), 1);
        assert!(
            planned[0].0.confidential,
            "a retried protected turn stays protected"
        );
        let after = confidential_ledger::read(&folder).expect("readable");
        assert!(after.plan_of("turno-1").is_none());
        assert!(after.is_marked(&bot_turn::reply_id("turno-1")));
    }

    #[test]
    fn a_stop_asked_before_the_engine_is_called_skips_it() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let (_folder, claim) = chat.begin("ada", &thread).expect("claimed");
        claim.answering(None, "wake-reply".to_owned());

        assert!(chat.stop("ada", &thread), "a turn is being answered");
        let answer = chat.ask("ada", &thread, "Pergunta", &TurnPlan::open(), &mut |_| {});

        assert!(answer.stopped);
        assert!(
            engine.asked.lock().expect("asked").is_empty(),
            "the engine is never called"
        );
        drop(claim);
    }

    #[test]
    fn retry_while_the_thread_answers_keeps_its_place_in_the_queue() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let earlier = ChatMessage::with_id("turno-0", Author::User, "Antiga.");
        left_behind(
            &chat,
            &thread,
            std::slice::from_ref(&earlier),
            &[running(&earlier)],
        );
        chat.recover();
        let (release, sent) = hold_answer(&chat, &engine, &thread, "turno-1", "Primeira");
        chat.queue_turn("ada", &thread, "turno-2", "Segunda", &mut |_| {})
            .expect("queued");

        assert_eq!(
            chat.retry("ada", &thread, "turno-0", &mut |_| {})
                .expect("queued again"),
            Submitted::Queued
        );
        release.send(()).expect("released");
        sent.join().expect("no panic").expect("answered");

        let asked = engine.asked.lock().expect("asked").clone();
        assert_eq!(asked.len(), 3);
        assert!(asked[0].ends_with("Primeira"));
        assert!(
            asked[1].ends_with("Antiga."),
            "the retry runs before what came after it"
        );
        assert!(asked[2].ends_with("Segunda"));
        let ids: Vec<String> = conversation(&chat, &thread)
            .into_iter()
            .map(|message| message.id)
            .collect();
        assert_eq!(
            ids,
            [
                "turno-0",
                "turno-0-reply",
                "turno-1",
                "turno-1-reply",
                "turno-2",
                "turno-2-reply"
            ]
        );
    }

    #[test]
    fn queued_messages_survive_a_reopen_and_run_only_when_asked() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let question = ChatMessage::with_id("turno-2", Author::User, "Segunda");
        left_behind(&chat, &thread, &[], &[queued(&question)]);

        chat.recover();

        assert_eq!(turns_of(&chat, &thread), vec![queued(&question)]);
        assert!(
            engine.asked.lock().expect("asked").is_empty(),
            "nothing runs on its own"
        );

        chat.run_queue("ada", &thread, &mut |_| {}).expect("ran");

        let asked = engine.asked.lock().expect("asked").clone();
        assert_eq!(asked.len(), 1);
        assert!(asked[0].ends_with("Segunda"));
        let ids: Vec<String> = conversation(&chat, &thread)
            .into_iter()
            .map(|message| message.id)
            .collect();
        assert_eq!(ids, ["turno-2", "turno-2-reply"]);
        assert!(turns_of(&chat, &thread).is_empty());
    }

    #[test]
    fn a_resume_runs_the_queue_after_its_answer() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let question = ChatMessage::with_id("turno-1", Author::User, "Segunda");
        left_behind(&chat, &thread, &[], &[queued(&question)]);

        let reply = chat
            .resume("ada", &thread, "Nota da Lynx.", &mut |_| {})
            .expect("resumed");

        assert_eq!(reply.author, Author::Bot);
        let asked = engine.asked.lock().expect("asked").clone();
        assert_eq!(asked.len(), 2);
        assert!(asked[0].contains("[Lynx] Nota da Lynx."));
        assert!(asked[1].ends_with("Segunda"));
        let messages = conversation(&chat, &thread);
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[1].text, "Segunda");
        assert!(turns_of(&chat, &thread).is_empty());
    }

    #[test]
    fn messages_queued_at_once_are_each_answered_once() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let (release, sent) = hold_answer(&chat, &engine, &thread, "turno-1", "Primeira");

        let queuing: Vec<_> = (2..=4)
            .map(|number| {
                let chat = Arc::clone(&chat);
                let thread = thread.clone();
                std::thread::spawn(move || {
                    chat.queue_turn(
                        "ada",
                        &thread,
                        &format!("turno-{number}"),
                        &format!("Mensagem {number}"),
                        &mut |_| {},
                    )
                })
            })
            .collect();
        for queue in queuing {
            assert_eq!(
                queue.join().expect("no panic").expect("queued"),
                Submitted::Queued
            );
        }
        release.send(()).expect("released");
        sent.join().expect("no panic").expect("answered");

        let asked = engine.asked.lock().expect("asked").clone();
        assert_eq!(asked.len(), 4);
        for number in 2..=4 {
            let text = format!("Mensagem {number}");
            assert_eq!(
                asked
                    .iter()
                    .filter(|prompt| prompt.ends_with(&text))
                    .count(),
                1
            );
        }
        assert_eq!(conversation(&chat, &thread).len(), 8);
        assert!(turns_of(&chat, &thread).is_empty());
    }

    #[test]
    fn stop_cancel_retry_and_queue_at_once_keep_each_turn_answered_at_most_once() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let earlier = ChatMessage::with_id("turno-0", Author::User, "Antiga.");
        left_behind(
            &chat,
            &thread,
            std::slice::from_ref(&earlier),
            &[running(&earlier)],
        );
        chat.recover();
        let (release, sent) = hold_answer(&chat, &engine, &thread, "turno-1", "Primeira");
        chat.queue_turn("ada", &thread, "turno-2", "Segunda", &mut |_| {})
            .expect("queued");

        let stopping = {
            let chat = Arc::clone(&chat);
            let thread = thread.clone();
            std::thread::spawn(move || chat.stop("ada", &thread))
        };
        let cancelling = {
            let chat = Arc::clone(&chat);
            let thread = thread.clone();
            std::thread::spawn(move || chat.cancel("ada", &thread, "turno-2"))
        };
        let retrying = {
            let chat = Arc::clone(&chat);
            let thread = thread.clone();
            std::thread::spawn(move || chat.retry("ada", &thread, "turno-0", &mut |_| {}))
        };
        let queuing = {
            let chat = Arc::clone(&chat);
            let thread = thread.clone();
            std::thread::spawn(move || {
                chat.queue_turn("ada", &thread, "turno-3", "Terceira", &mut |_| {})
            })
        };
        assert!(stopping.join().expect("no panic"));
        cancelling
            .join()
            .expect("no panic")
            .expect("the queued message is cancelled");
        assert!(matches!(
            retrying.join().expect("no panic"),
            Ok(Submitted::Queued)
        ));
        assert_eq!(
            queuing.join().expect("no panic").expect("queued"),
            Submitted::Queued
        );
        release.send(()).expect("released");
        sent.join().expect("no panic").expect("answered");

        let asked = engine.asked.lock().expect("asked").clone();
        assert_eq!(
            asked.len(),
            3,
            "the cancelled message never reaches the engine"
        );
        for text in ["Primeira", "Antiga.", "Terceira"] {
            assert_eq!(
                asked.iter().filter(|prompt| prompt.ends_with(text)).count(),
                1,
                "{text}"
            );
        }
        let messages = conversation(&chat, &thread);
        let ids: Vec<String> = messages.iter().map(|message| message.id.clone()).collect();
        let unique: HashSet<&String> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len(), "no message is kept twice");
        assert!(
            messages
                .iter()
                .find(|message| message.id == "turno-1-reply")
                .expect("the first answer")
                .stopped
        );
        assert!(turns_of(&chat, &thread).is_empty());
    }

    #[test]
    fn a_message_queued_during_a_resume_waits_for_it_and_is_answered_after() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let (started, started_rx) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        *engine.hold.lock().expect("hold") = Some((started, release_rx));
        let resuming = {
            let chat = Arc::clone(&chat);
            let thread = thread.clone();
            std::thread::spawn(move || chat.resume("ada", &thread, "Nota.", &mut |_| {}))
        };
        started_rx.recv().expect("the resume started");

        assert_eq!(
            chat.queue_turn("ada", &thread, "turno-1", "Segunda", &mut |_| {})
                .expect("queued"),
            Submitted::Queued
        );
        assert!(matches!(
            chat.send_streaming("ada", &thread, "Outra", &mut |_| {}),
            Err(BotError::Busy)
        ));
        assert!(matches!(
            chat.resume("ada", &thread, "Outra nota.", &mut |_| {}),
            Err(BotError::Busy)
        ));
        release.send(()).expect("released");

        resuming.join().expect("no panic").expect("resumed");
        let asked = engine.asked.lock().expect("asked").clone();
        assert_eq!(asked.len(), 2);
        assert!(asked[0].contains("[Lynx] Nota."));
        assert!(asked[1].ends_with("Segunda"));
        assert_eq!(conversation(&chat, &thread).len(), 3);
        assert!(turns_of(&chat, &thread).is_empty());
    }

    #[test]
    fn a_cancelled_retry_goes_back_to_interrupted_and_can_be_retried_again() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let earlier = ChatMessage::with_id("turno-0", Author::User, "Antiga.");
        left_behind(
            &chat,
            &thread,
            std::slice::from_ref(&earlier),
            &[running(&earlier)],
        );
        chat.recover();
        let (release, sent) = hold_answer(&chat, &engine, &thread, "turno-1", "Primeira");

        assert_eq!(
            chat.retry("ada", &thread, "turno-0", &mut |_| {})
                .expect("queued"),
            Submitted::Queued
        );
        chat.cancel("ada", &thread, "turno-0").expect("cancelled");
        assert_eq!(turns_of(&chat, &thread)[0].state, TurnState::Interrupted);
        release.send(()).expect("released");
        sent.join().expect("no panic").expect("answered");
        assert_eq!(
            engine.asked.lock().expect("asked").len(),
            1,
            "the cancelled retry never ran"
        );

        let Submitted::Answered { reply } = chat
            .retry("ada", &thread, "turno-0", &mut |_| {})
            .expect("retried again")
        else {
            panic!("a free thread answers the retry at once");
        };
        assert!(reply.ok);
        assert_eq!(engine.asked.lock().expect("asked").len(), 2);
        assert!(turns_of(&chat, &thread).is_empty());
    }

    #[test]
    fn a_stop_aimed_at_another_turn_leaves_the_answer_alone() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let (release, sent) = hold_answer(&chat, &engine, &thread, "turno-1", "Primeira");

        assert!(
            !chat.stop_turn("ada", &thread, "turno-9"),
            "not the turn being answered"
        );
        release.send(()).expect("released");

        let reply = sent.join().expect("no panic").expect("answered");
        assert!(reply.ok);
        assert!(
            !conversation(&chat, &thread)[1].stopped,
            "the answer ran to its end"
        );
    }

    #[test]
    fn stop_and_send_stops_only_its_turn_and_queues_behind_what_was_queued() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let (release, sent) = hold_answer(&chat, &engine, &thread, "turno-1", "Primeira");
        chat.queue_turn("ada", &thread, "turno-2", "Segunda", &mut |_| {})
            .expect("queued");

        let submitted = chat
            .stop_and_send(
                "ada",
                &thread,
                Some("turno-1"),
                "turno-3",
                "Terceira",
                &mut |_| {},
            )
            .expect("sent");
        assert_eq!(submitted, Submitted::Queued);
        release.send(()).expect("released");

        let first = sent.join().expect("no panic").expect("answered");
        assert_eq!(first.text, "em parte", "what was written stays");
        let asked = engine.asked.lock().expect("asked").clone();
        assert_eq!(asked.len(), 3);
        assert!(asked[0].ends_with("Primeira"));
        assert!(
            asked[1].ends_with("Segunda"),
            "what was queued first runs first"
        );
        assert!(asked[2].ends_with("Terceira"));
        let texts: Vec<String> = conversation(&chat, &thread)
            .into_iter()
            .map(|message| message.text)
            .collect();
        assert_eq!(
            texts,
            ["Primeira", "em parte", "Segunda", "olá", "Terceira", "olá"]
        );
        let stopped: Vec<bool> = conversation(&chat, &thread)
            .into_iter()
            .map(|message| message.stopped)
            .collect();
        assert_eq!(stopped, [false, true, false, false, false, false]);
    }

    #[test]
    fn a_stop_for_a_turn_that_already_ended_leaves_the_next_one_alone() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, engine, thread) = engine_chat(&dir);
        let (release, sent) = hold_answer(&chat, &engine, &thread, "turno-1", "Primeira");
        chat.queue_turn("ada", &thread, "turno-2", "Segunda", &mut |_| {})
            .expect("queued");
        // The first turn ends while the second is held in the engine.
        let (started, started_rx) = mpsc::channel();
        let (second_release, second_release_rx) = mpsc::channel();
        *engine.hold.lock().expect("hold") = Some((started, second_release_rx));
        release.send(()).expect("released");
        started_rx.recv().expect("the second turn started");

        assert!(
            !chat.stop_turn("ada", &thread, "turno-1"),
            "it already ended"
        );
        assert!(
            chat.stop_turn("ada", &thread, "turno-2"),
            "it is the one answered"
        );
        second_release.send(()).expect("released");

        sent.join().expect("no panic").expect("answered");
        let messages = conversation(&chat, &thread);
        assert!(!messages[1].stopped, "the first answer was not touched");
        assert!(
            messages[3].stopped,
            "the second answer was stopped by its own id"
        );
    }

    #[test]
    fn a_wake_streams_its_reply_and_the_queue_it_runs() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, _engine, thread) = engine_chat(&dir);
        let streamed = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&streamed);
        chat.attach_stream(Arc::new(move |key: &str, author: &str, piece: &str| {
            seen.lock().expect("streamed").push((
                key.to_owned(),
                author.to_owned(),
                piece.to_owned(),
            ));
        }));
        let question = ChatMessage::with_id("turno-1", Author::User, "Segunda");
        left_behind(&chat, &thread, &[], &[queued(&question)]);

        chat.wake(&SessionKey::of("ada", &thread), "Nota da Lynx.");
        chat.run_wakes(&SessionKey::of("ada", &thread));

        let streamed = streamed.lock().expect("streamed").clone();
        assert_eq!(
            streamed.len(),
            2,
            "the wake's answer and the queued one each stream"
        );
        let key = bot_thread::key_of("ada", &thread);
        assert!(
            streamed
                .iter()
                .all(|(k, author, _)| k == &key && author == "ada")
        );
        assert!(turns_of(&chat, &thread).is_empty());
        assert_eq!(conversation(&chat, &thread).len(), 3);
    }

    #[test]
    fn the_screen_is_told_when_a_thread_turns_change() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, _engine, thread) = engine_chat(&dir);
        let told = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&told);
        chat.attach_turns_changed(Arc::new(move |key: &str| {
            seen.lock().expect("told").push(key.to_owned());
        }));

        chat.send_turn("ada", &thread, "turno-1", "Oi", &mut |_| {})
            .expect("answered");

        let told = told.lock().expect("told").clone();
        assert_eq!(told.len(), 3, "queued, dispatched and answered each tell");
        assert!(
            told.iter()
                .all(|key| key == &bot_thread::key_of("ada", &thread))
        );
    }

    #[test]
    fn there_is_nothing_to_stop_when_the_bot_is_not_answering() {
        let dir = TempDir::new().expect("a temporary folder");
        assert!(!chat(&dir).stop("ada", "t1"));
    }

    #[test]
    fn a_bot_that_is_answering_cannot_be_deleted_until_it_finishes() {
        let dir = TempDir::new().expect("a temporary folder");
        let bots = dir.path().join("bots");
        BotFolder::open(&bots, "ada").expect("the folder opens");
        let chat = chat(&dir);
        lock(&chat.busy).insert(turn_key("ada", "t1"));

        assert!(matches!(chat.delete("ada"), Err(BotError::Busy)));
        assert!(bots.join("ada").exists());

        lock(&chat.busy).remove(&turn_key("ada", "t1"));
        chat.delete("ada")
            .expect("deleted once it is not answering");
        assert!(!bots.join("ada").exists());
    }

    #[test]
    fn every_fourth_turn_of_a_thread_is_the_time_to_file_its_memory() {
        let dir = TempDir::new().expect("a temporary folder");
        let chat = chat(&dir);

        let due: Vec<bool> = (0..4).map(|_| chat.count_turn("ada", "t1")).collect();
        assert_eq!(due, [false, false, false, true]);
        assert!(!chat.count_turn("ada", "t2"), "another thread counts apart");

        // Filing starts the count again.
        chat.file_memory("ada", "t1");
        assert_eq!(
            (0..4)
                .map(|_| chat.count_turn("ada", "t1"))
                .collect::<Vec<_>>(),
            [false, false, false, true]
        );
    }

    /// Talks to a real bot for four turns, waits for its memory to be filed, then asks in a new thread
    /// for something only a topic holds. It needs the Claude CLI signed in, so it is ignored by default:
    /// `cargo test bot_remembers_across -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bot_remembers_across_threads_through_captured_topics() {
        use super::super::bot_folder::{self, BotSetup};

        let root = TempDir::new().expect("a temporary folder");
        let bots = root.path().join("bots");
        let folder = BotFolder::open(&bots, "ada").expect("the bot is made");
        bot_folder::update_setup(
            &bots,
            "ada",
            BotSetup {
                provider: "claude".to_owned(),
                model: Some("haiku".to_owned()),
                team: None,
            },
        )
        .expect("the model is set");
        let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
        let chat = Arc::new(BotChat::new(
            bots.clone(),
            Arc::new(ClaudeCli::new(bots, home)),
        ));
        chat.attach_capture(Arc::new(|| true));

        let first = chat.threads("ada").expect("threads").remove(0).id;
        for message in [
            "Oi! Eu me chamo Marina e sou vegetariana.",
            "Vou para Lisboa dia 12 de dezembro e o meu hotel fica no bairro do Chiado.",
            "Quero um roteiro de comida vegetariana por lá.",
            "Obrigada! Responda só com ok.",
        ] {
            chat.send_streaming("ada", &first, message, &mut |_| {})
                .expect("answered");
            BotChat::after_turn(Arc::clone(&chat), "ada".to_owned(), first.clone());
        }
        let started = std::time::Instant::now();
        while bot_topics::list(folder.dir()).is_empty() && started.elapsed().as_secs() < 90 {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        println!("MEMORY:\n{}", bot_memory::read(folder.dir()));
        println!("TOPICS: {:?}", bot_topics::list(folder.dir()));
        assert!(
            !bot_topics::list(folder.dir()).is_empty(),
            "nothing was filed"
        );

        let second = chat.create_thread("ada").expect("thread").id;
        let reply = chat
            .send_streaming(
                "ada",
                &second,
                "Em que bairro fica o meu hotel mesmo?",
                &mut |_| {},
            )
            .expect("answered");
        println!("REPLY: {}", reply.text);
        assert!(reply.text.contains("Chiado"), "{}", reply.text);
    }
}
