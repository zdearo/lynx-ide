//! A channel's conversation. Who answers a message is decided in order: the members named with @;
//! the only member there is; Jev, when the user turned it on; and otherwise the router, which reads
//! the conversation and picks. The members answer one after the other, each reading the conversation
//! up to that point, so a later one can react to an earlier one.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use chrono::{DateTime, FixedOffset, Local};
use serde_json::Value;

use super::bot_activity::{self, ActivityNotify, ActivitySnapshot, TurnTrace};
use super::bot_chat::{Turn, reply_of};
use super::bot_conversation::{self, Author, ChatMessage, MAX_MESSAGE};
use super::bot_folder::{self, BotDetail, BotError};
use super::channel::{self, ChannelSettings, ChannelSummary, NewChannel};
use super::claude_cli::{ClaudeAnswer, ClaudeCli};
use super::conversation_key::SessionKey;
use super::jev_decider::{Member, Question, RoomDecider, Route};
use super::turn_note;

/// Told to the router: it only picks who answers, and never answers the person.
const ROUTER_INSTRUCTIONS: &str = "Você escolhe quais membros de um canal respondem à última mensagem da pessoa. Responda somente com JSON, no formato {\"answer\": [\"id\", ...]}, com os ids dos membros que devem responder, na ordem em que devem falar. Use uma lista vazia se ninguém deve responder. Não escreva mais nada.";
/// How much of a member's instructions the router reads, in characters.
const MEMBER_SUMMARY: usize = 160;
/// Most hand-offs one message of the person can start, so two members who name each other stop. The
/// members the message names with @ are not hand-offs, and always answer.
const MAX_HANDOFFS: usize = 5;

/// What a channel's send reports while it runs. The app turns each call into an event.
pub trait ChannelSink {
    /// A piece of an answer, as the member writes it.
    fn text(&mut self, author: &str, piece: &str);
    /// Where the answer stands: `routing`, `answering` with the member writing, or `idle`. `waiting`
    /// are the members who answer after that one.
    fn status(&mut self, phase: &str, author: Option<&str>, waiting: &[String]);
    /// A message saved to the conversation.
    fn message(&mut self, message: &ChatMessage);
}

pub struct ChannelChat {
    bots_dir: PathBuf,
    channels_dir: PathBuf,
    claude: Arc<ClaudeCli>,
    file: Mutex<()>,
    /// The channels whose members are answering right now.
    busy: Mutex<HashSet<String>>,
    /// Jev, once the app has one. Without it the router picks.
    decider: OnceLock<Arc<dyn RoomDecider>>,
    activity: OnceLock<ActivityNotify>,
    /// What stops the answer of each channel that is answering.
    stops: Mutex<HashMap<String, Arc<StopState>>>,
}

/// Whether the person stopped a channel's answer, and who is writing, so that one is stopped too.
#[derive(Default)]
struct StopState {
    stopped: AtomicBool,
    speaker: Mutex<Option<String>>,
}

impl ChannelChat {
    pub fn new(bots_dir: PathBuf, channels_dir: PathBuf, claude: Arc<ClaudeCli>) -> Self {
        Self {
            bots_dir,
            channels_dir,
            claude,
            file: Mutex::new(()),
            busy: Mutex::new(HashSet::new()),
            decider: OnceLock::new(),
            activity: OnceLock::new(),
            stops: Mutex::new(HashMap::new()),
        }
    }

    /// Stops the answer of a channel: the member writing now, and the ones waiting to write. What was
    /// written stays. Returns whether the channel was answering.
    pub fn stop(&self, id: &str) -> bool {
        let state = self
            .stops
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned();
        let Some(state) = state else {
            return false;
        };
        state.stopped.store(true, Ordering::SeqCst);
        let speaker = state
            .speaker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(speaker) = speaker {
            self.claude.stop(&run_session(&speaker, id));
        }
        true
    }

    /// Lets a decision model pick who answers a message that names nobody.
    pub fn attach_decider(&self, decider: Arc<dyn RoomDecider>) {
        let _ = self.decider.set(decider);
    }

    pub fn attach_activity(&self, notify: ActivityNotify) {
        let _ = self.activity.set(notify);
    }

    pub fn activity(
        &self,
        id: &str,
        after: Option<u32>,
        replies: &[String],
    ) -> Result<ActivitySnapshot, BotError> {
        let (dir, _) = channel::open(&self.channels_dir, id)?;
        bot_activity::snapshot(&dir, after, replies)
    }

    pub fn list(&self) -> Result<Vec<ChannelSummary>, BotError> {
        channel::list(&self.channels_dir)
    }

    pub fn update_members(
        &self,
        id: &str,
        members: Vec<String>,
    ) -> Result<ChannelSummary, BotError> {
        channel::update_members(&self.channels_dir, &self.bots_dir, id, members)
    }

    pub fn create(&self, channel: NewChannel) -> Result<ChannelSummary, BotError> {
        channel::create(&self.channels_dir, &self.bots_dir, channel)
    }

    /// Removes a channel with its conversation. A channel that is answering cannot be removed until it
    /// has finished. The lock is held through the removal, so no answer can start in between.
    pub fn delete(&self, id: &str) -> Result<(), BotError> {
        let busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        if busy.contains(id) {
            return Err(BotError::ChannelBusy);
        }
        channel::delete(&self.channels_dir, id)
    }

    /// Checks the channel exists and marks it answering, so a delete or a second answer waits for this one.
    fn begin(&self, id: &str) -> Result<(PathBuf, ChannelSettings, Turn<'_>), BotError> {
        let mut busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        let (dir, settings) = channel::open(&self.channels_dir, id)?;
        if !busy.insert(id.to_owned()) {
            return Err(BotError::ChannelBusy);
        }
        let turn = Turn {
            busy: &self.busy,
            id: id.to_owned(),
        };
        Ok((dir, settings, turn))
    }

    pub fn history_page(
        &self,
        id: &str,
        before: Option<&str>,
        around: Option<&str>,
        after: Option<&str>,
        limit: u32,
    ) -> Result<bot_conversation::ConversationPage, BotError> {
        let (dir, _) = channel::open(&self.channels_dir, id)?;
        let _guard = self.lock();
        match (around, after) {
            (Some(anchor), _) => bot_conversation::page_around(&dir, anchor, limit),
            (None, Some(cursor)) => bot_conversation::page_after(&dir, cursor, limit),
            (None, None) => bot_conversation::page(&dir, before, limit),
        }
    }

    /// The conversation of a channel, oldest message first.
    pub fn history(&self, id: &str) -> Result<Vec<ChatMessage>, BotError> {
        let (dir, _) = channel::open(&self.channels_dir, id)?;
        let _guard = self.lock();
        bot_conversation::read(&dir)
    }

    /// Sends the person's message and lets the members answer, one after the other. The sink hears each
    /// message as it is saved, the status of the answer, and the pieces of each answer as they are written.
    pub fn send_streaming(
        &self,
        id: &str,
        text: &str,
        sink: &mut dyn ChannelSink,
    ) -> Result<(), BotError> {
        self.send_with(id, text, sink, |bot, prompt, sink| {
            self.claude
                .ask_streaming(&run_session(bot, id), prompt, &mut |piece| {
                    sink.text(bot, piece)
                })
        })
    }

    fn send_with(
        &self,
        id: &str,
        text: &str,
        sink: &mut dyn ChannelSink,
        mut answer_member: impl FnMut(&str, &str, &mut dyn ChannelSink) -> ClaudeAnswer,
    ) -> Result<(), BotError> {
        let text = text.trim();
        if text.is_empty() || text.chars().count() > MAX_MESSAGE {
            return Err(BotError::InvalidMessage);
        }
        let (dir, settings, _turn) = self.begin(id)?;
        // A channel cannot keep what a confidential bot reads or writes, so those bots take no part in it.
        let (members, confidential): (Vec<BotDetail>, Vec<BotDetail>) = self
            .members(&settings.members)
            .into_iter()
            .partition(|bot| !self.claude.plan_of(&bot.id).confidential);
        let mut context = self.history_of(&dir)?;
        let message = ChatMessage::new(Author::User, text);
        self.save(&dir, message.clone(), sink)?;
        context.push(message);
        for bot in &confidential {
            self.save(
                &dir,
                ChatMessage::new(Author::Error, &confidential_notice(bot)),
                sink,
            )?;
        }
        if members.is_empty() {
            sink.status("idle", None, &[]);
            return Ok(());
        }

        sink.status("routing", None, &[]);
        let order = self.order(&dir, &settings.name, text, &context, &members, sink)?;
        let mut queue: VecDeque<String> = order.into();
        let mut used = 0;
        let mut warned = false;
        let stop = Arc::new(StopState::default());
        self.stops
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.to_owned(), Arc::clone(&stop));
        let _registered = StopRegistered {
            stops: &self.stops,
            channel: id,
        };
        while let Some(member) = queue.pop_front() {
            if stop.stopped.load(Ordering::SeqCst) {
                break;
            }
            let Some(bot) = members.iter().find(|bot| bot.id == member) else {
                continue;
            };
            let waiting: Vec<String> = queue.iter().cloned().collect();
            sink.status("answering", Some(bot.id.as_str()), &waiting);
            let prompt = answer_prompt(Local::now().fixed_offset(), &context, &members, bot);
            *stop.speaker.lock().unwrap_or_else(PoisonError::into_inner) = Some(bot.id.clone());
            let reply_id = uuid::Uuid::new_v4().to_string();
            let trace = TurnTrace::begin(
                &dir,
                run_session(&bot.id, id).conversation().to_string(),
                &bot.id,
                reply_id.clone(),
                self.claude.plan_of(&bot.id).confidential,
                self.activity.get().cloned(),
            );
            let answer = trace.observe(|| answer_member(&bot.id, &prompt, sink));
            *stop.speaker.lock().unwrap_or_else(PoisonError::into_inner) = None;
            if self.claude.plan_of(&bot.id).confidential {
                // A newly protected response cannot publish its reply or history.
                trace.discard();
                self.save(
                    &dir,
                    ChatMessage::new(Author::Error, &confidential_notice(bot)),
                    sink,
                )?;
                break;
            }
            let mut reply = reply_of(&answer).spoken_by(&bot.id);
            reply.id = reply_id;
            let mut notice = None;
            if answer.ok && !answer.stopped {
                let mut handed = handoffs(&answer.text, &bot.id, &members, &queue);
                let cut = handed.split_off(handed.len().min(MAX_HANDOFFS - used));
                used += handed.len();
                queue.extend(handed);
                if !cut.is_empty() && !warned {
                    warned = true;
                    notice = Some(limit_notice(&members, &cut));
                }
            }
            self.save(&dir, reply.clone(), sink)?;
            trace.finish(&answer);
            context.push(reply);
            if let Some(text) = notice {
                self.save(&dir, ChatMessage::new(Author::Error, &text), sink)?;
            }
            if answer.stopped {
                break;
            }
        }
        sink.status("idle", None, &[]);
        Ok(())
    }

    /// Who answers, in order. Members named with @ answer and nobody else, and a channel with one
    /// member needs no choosing. Otherwise Jev picks one member, or all of them, and falls back to the
    /// first member when it is not sure. With Jev off, the router picks; a router that fails is kept
    /// as an error line, and then nobody answers.
    fn order(
        &self,
        dir: &Path,
        room: &str,
        text: &str,
        context: &[ChatMessage],
        members: &[BotDetail],
        sink: &mut dyn ChannelSink,
    ) -> Result<Vec<String>, BotError> {
        let named = mentioned(text, members);
        if !named.is_empty() {
            return Ok(named);
        }
        if let [only] = members {
            return Ok(vec![only.id.clone()]);
        }
        let Some(first) = members.first() else {
            return Ok(Vec::new());
        };
        if let Some(decider) = self.decider.get() {
            match decider.choose(&question_for(room, text, context, members)) {
                Route::Member { id, .. } => return Ok(vec![id]),
                Route::Everyone { .. } => {
                    return Ok(members.iter().map(|bot| bot.id.clone()).collect());
                }
                Route::Fallback(_) => return Ok(vec![first.id.clone()]),
                Route::Off => {}
            }
        }
        // A channel with ChatGPT bots only should not require Claude Code just to route a message.
        // Keep the existing routing engine in rooms that already use Claude.
        let router = if members.iter().any(|bot| bot.provider == "claude") {
            None
        } else {
            members
                .iter()
                .find(|bot| bot.provider == "chatgpt")
                .map(|bot| bot_folder::folder_of(&self.bots_dir, &bot.id))
                .transpose()?
        };
        let routed = self.claude.ask_in(
            router.as_deref().unwrap_or(dir),
            ROUTER_INSTRUCTIONS,
            &route_prompt(context, members),
        );
        if !routed.ok {
            self.save(dir, ChatMessage::new(Author::Error, &routed.text), sink)?;
            Ok(Vec::new())
        } else if let Some(picked) = parse_route(&routed.text, members) {
            Ok(picked)
        } else {
            let failure = ChatMessage::new(Author::Error, "Could not decide who answers.");
            self.save(dir, failure, sink)?;
            Ok(Vec::new())
        }
    }

    /// The members the channel names that are still bots. A bot deleted since is left out.
    fn members(&self, ids: &[String]) -> Vec<BotDetail> {
        ids.iter()
            .filter_map(|id| bot_folder::detail(&self.bots_dir, id).ok())
            .collect()
    }

    fn history_of(&self, dir: &Path) -> Result<Vec<ChatMessage>, BotError> {
        let _guard = self.lock();
        bot_conversation::read(dir)
    }

    fn record(&self, dir: &Path, messages: &[ChatMessage]) -> Result<(), BotError> {
        let _guard = self.lock();
        bot_conversation::append(dir, messages)
    }

    /// Saves a message, and tells the sink it is there.
    fn save(
        &self,
        dir: &Path,
        message: ChatMessage,
        sink: &mut dyn ChannelSink,
    ) -> Result<(), BotError> {
        self.record(dir, std::slice::from_ref(&message))?;
        sink.message(&message);
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.file.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Takes a channel off the list of those that can be stopped when its answer ends.
struct StopRegistered<'a> {
    stops: &'a Mutex<HashMap<String, Arc<StopState>>>,
    channel: &'a str,
}

impl Drop for StopRegistered<'_> {
    fn drop(&mut self) {
        self.stops
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(self.channel);
    }
}

/// The session of a bot's turn in a channel, told apart from the turns of its threads.
fn run_session(bot: &str, channel: &str) -> SessionKey {
    SessionKey::Channel {
        bot: bot.to_owned(),
        id: channel.to_owned(),
    }
}

/// Labels each line of a channel's conversation: the person, or the member who wrote it.
fn labeller(members: &[BotDetail]) -> impl Fn(&ChatMessage) -> String + '_ {
    move |turn| match turn.author {
        Author::User => "Pessoa".to_owned(),
        _ => turn
            .speaker
            .as_deref()
            .and_then(|id| members.iter().find(|bot| bot.id == id))
            .map_or_else(|| "Bot".to_owned(), |bot| bot.name.clone()),
    }
}

/// What Jev is asked: the room, the members with what each does, the lines before the new message, and
/// the new message itself.
fn question_for(
    room: &str,
    text: &str,
    context: &[ChatMessage],
    members: &[BotDetail],
) -> Question {
    let label = labeller(members);
    let earlier = context.len().saturating_sub(1);
    Question {
        room: room.to_owned(),
        humans: vec!["Pessoa".to_owned()],
        members: members
            .iter()
            .map(|bot| Member {
                id: bot.id.clone(),
                name: bot.name.clone(),
                title: bot.team.clone(),
                description: bot.instructions.clone(),
            })
            .collect(),
        recent: context[..earlier]
            .iter()
            .filter(|turn| turn.author != Author::Error)
            .map(|turn| (label(turn), turn.text.clone()))
            .collect(),
        message: ("Pessoa".to_owned(), text.to_owned()),
    }
}

fn route_prompt(context: &[ChatMessage], members: &[BotDetail]) -> String {
    let roster = members
        .iter()
        .map(|bot| {
            let team = bot
                .team
                .as_deref()
                .map(|team| format!(" ({team})"))
                .unwrap_or_default();
            let summary: String = bot
                .instructions
                .trim()
                .chars()
                .take(MEMBER_SUMMARY)
                .collect();
            format!("- {}: {}{team} — {summary}", bot.id, bot.name)
        })
        .collect::<Vec<_>>()
        .join("\n");
    let conversation = bot_conversation::lines(context, &labeller(members));
    format!(
        "Membros do canal:\n{roster}\n\nConversa até agora, da mais antiga para a mais nova:\n{conversation}\n\nDecida quem responde à última mensagem da pessoa."
    )
}

/// What a member is asked to answer: the note of the turn, the conversation, and the message to answer.
fn answer_prompt(
    now: DateTime<FixedOffset>,
    context: &[ChatMessage],
    members: &[BotDetail],
    bot: &BotDetail,
) -> String {
    let conversation = bot_conversation::lines(context, &labeller(members));
    let roster: Vec<String> = members.iter().map(member_label).collect();
    let note = turn_note::note(now, &bot.name, bot.team.as_deref(), &roster);
    format!(
        "{note}\n\nConversa neste canal, da mais antiga para a mais nova:\n{conversation}\n\nResponda à última mensagem, como {}.",
        bot.name
    )
}

/// A member as the channel names it: its name, and its team in brackets when it has one.
fn member_label(bot: &BotDetail) -> String {
    match &bot.team {
        Some(team) => format!("{} ({team})", bot.name),
        None => bot.name.clone(),
    }
}

/// The ids the router picked, from the JSON it wrote somewhere in its answer. Ids that are not
/// members are dropped, and a repeated one counts once. No JSON at all is `None`.
fn parse_route(text: &str, members: &[BotDetail]) -> Option<Vec<String>> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end < start {
        return None;
    }
    let value: Value = serde_json::from_str(&text[start..=end]).ok()?;
    let mut picked: Vec<String> = Vec::new();
    for id in value
        .get("answer")?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
    {
        let is_member = members.iter().any(|bot| bot.id == id);
        if is_member && !picked.iter().any(|picked| picked == id) {
            picked.push(id.to_owned());
        }
    }
    Some(picked)
}

/// The members a message names with @, by name, in the order of the channel.
fn mentioned(text: &str, members: &[BotDetail]) -> Vec<String> {
    let lower = text.to_lowercase();
    members
        .iter()
        .filter(|bot| lower.contains(&format!("@{}", bot.name.to_lowercase())))
        .map(|bot| bot.id.clone())
        .collect()
}

/// The members a reply hands the turn to: the ones it names with @, except the speaker itself and the
/// ones already waiting, which will answer anyway.
fn handoffs(
    reply: &str,
    speaker: &str,
    members: &[BotDetail],
    waiting: &VecDeque<String>,
) -> Vec<String> {
    mentioned(reply, members)
        .into_iter()
        .filter(|id| id.as_str() != speaker && !waiting.contains(id))
        .collect()
}

/// The line the person reads when the hand-off limit keeps some members from being asked.
fn confidential_notice(bot: &BotDetail) -> String {
    format!(
        "{} has confidential sources, and a channel cannot keep what they read or write: {} does not answer here.",
        bot.name, bot.name
    )
}

fn limit_notice(members: &[BotDetail], cut: &[String]) -> String {
    let names: Vec<&str> = members
        .iter()
        .filter(|bot| cut.contains(&bot.id))
        .map(|bot| bot.name.as_str())
        .collect();
    format!(
        "Automatic @ handoff limit reached ({MAX_HANDOFFS} per message). Not asked: {}. Mention them with @ to ask again.",
        names.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use serde_json::json;
    use tempfile::TempDir;

    use crate::bots::bot_mcp;
    use crate::bots::mcp_confidential::{self, ConfidentialSources};
    use crate::bots::mcp_gate::connection_identity;

    use super::*;

    /// A decider that always gives one route, and keeps the new message of each question it was asked.
    struct Fixed(Route, Mutex<Vec<(String, usize)>>);

    impl Fixed {
        fn new(route: Route) -> Arc<Self> {
            Arc::new(Self(route, Mutex::new(Vec::new())))
        }

        fn asked(&self) -> Vec<(String, usize)> {
            self.1.lock().expect("the log").clone()
        }
    }

    impl RoomDecider for Fixed {
        fn choose(&self, question: &Question) -> Route {
            self.1
                .lock()
                .expect("the log")
                .push((question.message.1.clone(), question.recent.len()));
            self.0.clone()
        }
    }

    /// The CLI as the app builds it: its confidential sources are attached, empty unless a test grants something.
    fn attached_cli(bots: PathBuf, root: &Path) -> Arc<ClaudeCli> {
        let cli = ClaudeCli::new(bots, root.to_path_buf());
        cli.attach_confidential(Arc::new(ConfidentialSources::new(
            root.join(mcp_confidential::FILE_NAME),
        )));
        Arc::new(cli)
    }

    fn chat_in(root: &Path) -> ChannelChat {
        let bots = root.join("bots");
        let claude = attached_cli(bots.clone(), root);
        ChannelChat::new(bots, root.join("channels"), claude)
    }

    fn who_answers(
        chat: &ChannelChat,
        root: &Path,
        text: &str,
        context: &[ChatMessage],
    ) -> Vec<String> {
        let members = [member("ada", "Ada"), member("bento", "Bento")];
        chat.order(root, "dev", text, context, &members, &mut Silent)
            .expect("an order")
    }

    #[test]
    fn a_member_named_with_at_answers_alone_and_jev_is_not_asked() {
        let root = TempDir::new().expect("temp dir");
        let chat = chat_in(root.path());
        let jev = Fixed::new(Route::Everyone { probability: 0.9 });
        chat.attach_decider(jev.clone());

        assert_eq!(
            who_answers(&chat, root.path(), "@Bento olha isso", &[]),
            ["bento"]
        );
        assert!(jev.asked().is_empty());
    }

    #[test]
    fn a_channel_with_one_member_needs_no_choosing() {
        let root = TempDir::new().expect("temp dir");
        let chat = chat_in(root.path());
        let jev = Fixed::new(Route::Fallback("not sure"));
        chat.attach_decider(jev.clone());

        let order = chat
            .order(
                root.path(),
                "dev",
                "oi",
                &[],
                &[member("ada", "Ada")],
                &mut Silent,
            )
            .expect("an order");

        assert_eq!(order, ["ada"]);
        assert!(jev.asked().is_empty());
    }

    #[test]
    fn jev_picks_one_member_or_all_and_falls_back_to_the_first() {
        let root = TempDir::new().expect("temp dir");
        let earlier = ChatMessage::new(Author::User, "bom dia");
        let new = ChatMessage::new(Author::User, "quem revisa o botão?");
        let context = [earlier, new];

        let chat = chat_in(root.path());
        let jev = Fixed::new(Route::Member {
            id: "bento".to_owned(),
            probability: 0.9,
        });
        chat.attach_decider(jev.clone());
        assert_eq!(
            who_answers(&chat, root.path(), "quem revisa o botão?", &context),
            ["bento"]
        );
        assert_eq!(
            jev.asked(),
            [("quem revisa o botão?".to_owned(), 1)],
            "the new message is the question, and only the lines before it are context"
        );

        let chat = chat_in(root.path());
        chat.attach_decider(Fixed::new(Route::Everyone { probability: 0.8 }));
        assert_eq!(
            who_answers(&chat, root.path(), "todos", &context),
            ["ada", "bento"]
        );

        let chat = chat_in(root.path());
        chat.attach_decider(Fixed::new(Route::Fallback("timed out")));
        assert_eq!(who_answers(&chat, root.path(), "hm", &context), ["ada"]);
    }

    fn member(id: &str, name: &str) -> BotDetail {
        BotDetail {
            id: id.to_owned(),
            name: name.to_owned(),
            title: None,
            color: "sky".to_owned(),
            provider: "claude".to_owned(),
            model: None,
            instructions: "Ajude.".to_owned(),
            folder: String::new(),
            team: None,
        }
    }

    #[test]
    fn a_member_is_told_the_time_its_name_and_who_else_is_in_the_channel() {
        let ada = BotDetail {
            team: Some("infra".to_owned()),
            ..member("ada", "Ada")
        };
        let members = vec![ada, member("bento", "Bento")];
        let now = FixedOffset::west_opt(3 * 3600)
            .expect("a valid offset")
            .with_ymd_and_hms(2026, 10, 23, 14, 5, 0)
            .single()
            .expect("a real time");

        let prompt = answer_prompt(now, &[], &members, &members[0]);

        assert!(prompt.starts_with(
            "Agora: sexta-feira, 23/10/2026, 14:05 (UTC-03:00).\nVocê é Ada (equipe infra).\nMembros do canal: Ada (infra), Bento.\n\n"
        ));
        assert!(prompt.ends_with("como Ada."));
    }

    #[test]
    fn a_reply_hands_the_turn_to_the_members_it_names() {
        let members = [
            member("ada", "Ada"),
            member("bento", "Bento"),
            member("carla", "Carla"),
        ];
        let waiting: VecDeque<String> = ["carla".to_owned()].into();

        assert_eq!(
            handoffs("Pronto. @Bento, revise.", "ada", &members, &waiting),
            vec!["bento".to_owned()]
        );
        assert!(
            handoffs(
                "Feito, não preciso de mais ninguém.",
                "ada",
                &members,
                &waiting
            )
            .is_empty()
        );
        // A member already waiting is not queued twice, and a member does not hand to itself.
        assert!(handoffs("@Carla e @Ada, sigam.", "ada", &members, &waiting).is_empty());
    }

    #[test]
    fn the_router_picks_members_once_and_only_members() {
        let members = [member("ada", "Ada"), member("bento", "Bento")];

        let picked = parse_route(
            r#"{"answer": ["bento", "ghost", "bento", "ada"]}"#,
            &members,
        );
        assert_eq!(picked, Some(vec!["bento".to_owned(), "ada".to_owned()]));
        assert_eq!(
            parse_route("```json\n{\"answer\": []}\n```", &members),
            Some(Vec::new())
        );
        assert_eq!(parse_route("não sei dizer", &members), None);
    }

    #[test]
    fn a_name_written_with_at_is_a_mention() {
        let members = [member("ada", "Ada"), member("bento", "Bento")];

        assert_eq!(
            mentioned("@bento, você viu isso?", &members),
            vec!["bento".to_owned()]
        );
        assert!(mentioned("sem menção", &members).is_empty());
    }

    #[test]
    fn a_channel_that_does_not_exist_or_an_empty_message_is_refused() {
        let root = TempDir::new().expect("temp dir");
        let bots = root.path().join("bots");
        let chat = ChannelChat::new(
            bots.clone(),
            root.path().join("channels"),
            attached_cli(bots, root.path()),
        );

        assert!(matches!(
            chat.send_streaming("nao-existe", "oi", &mut Silent),
            Err(BotError::UnknownChannel)
        ));
        assert!(matches!(
            chat.send_streaming("nao-existe", "   ", &mut Silent),
            Err(BotError::InvalidMessage)
        ));
    }

    #[test]
    fn a_channel_that_is_answering_cannot_be_deleted_until_it_finishes() {
        let root = TempDir::new().expect("temp dir");
        let bots = root.path().join("bots");
        let chat = ChannelChat::new(
            bots.clone(),
            root.path().join("channels"),
            attached_cli(bots, root.path()),
        );
        chat.create(NewChannel {
            name: "Infra".to_owned(),
            members: Vec::new(),
        })
        .expect("create");
        // Stands in for an answer that is still being written.
        chat.busy.lock().expect("lock").insert("infra".to_owned());

        assert!(matches!(chat.delete("infra"), Err(BotError::ChannelBusy)));
        assert!(matches!(
            chat.send_streaming("infra", "oi", &mut Silent),
            Err(BotError::ChannelBusy)
        ));
        chat.busy.lock().expect("lock").remove("infra");
        chat.delete("infra").expect("deleted once it has finished");
        assert!(chat.list().expect("list").is_empty());
    }

    /// Ignores everything: for the tests that only check what is refused.
    struct Silent;

    impl ChannelSink for Silent {
        fn text(&mut self, _author: &str, _piece: &str) {}
        fn status(&mut self, _phase: &str, _author: Option<&str>, _waiting: &[String]) {}
        fn message(&mut self, _message: &ChatMessage) {}
    }

    /// Records what the sink hears, in order.
    #[derive(Default)]
    struct Heard(Vec<String>);

    impl ChannelSink for Heard {
        fn text(&mut self, author: &str, _piece: &str) {
            self.0.push(format!("text {author}"));
        }
        fn status(&mut self, phase: &str, author: Option<&str>, _waiting: &[String]) {
            self.0
                .push(format!("status {phase} {}", author.unwrap_or("-")));
        }
        fn message(&mut self, message: &ChatMessage) {
            self.0.push(format!(
                "message {:?} {}",
                message.author,
                message.speaker.as_deref().unwrap_or("-")
            ));
        }
    }

    /// A channel of two bots, Ada and Bento. Returns the channel's id and the bots' ids.
    fn two_bot_channel(chat: &ChannelChat) -> (String, Vec<String>) {
        use super::super::bot_folder::NewBot;

        let members = ["Ada", "Bento"].map(|name| {
            bot_folder::create(
                &chat.bots_dir,
                NewBot {
                    name: name.to_owned(),
                    color: "sky".to_owned(),
                    provider: "claude".to_owned(),
                    model: None,
                    instructions: "Ajude.".to_owned(),
                    team: None,
                },
            )
            .expect("create a bot")
            .id
        });
        let channel = chat
            .create(NewChannel {
                name: "Loop".to_owned(),
                members: members.to_vec(),
            })
            .expect("create a channel");
        (channel.id, members.to_vec())
    }

    #[test]
    fn a_two_bot_cycle_ends_at_the_handoff_limit_for_each_message() {
        let root = TempDir::new().expect("temp dir");
        let chat = chat_in(root.path());
        let (channel, members) = two_bot_channel(&chat);

        for original in ["@Ada @Bento start", "@Ada @Bento again"] {
            let before = chat.history(&channel).expect("history").len();
            let mut heard = Heard::default();
            let mut speakers = Vec::new();
            chat.send_with(&channel, original, &mut heard, |id, prompt, _| {
                assert!(
                    speakers.len() < members.len() + MAX_HANDOFFS,
                    "the channel started a reply beyond its handoff limit"
                );
                speakers.push(id.to_owned());
                assert!(!prompt.contains("Automatic @ handoff limit"));
                ClaudeAnswer {
                    ok: true,
                    text: if id == members[0] { "@Bento" } else { "@Ada" }.to_owned(),
                    stopped: false,
                }
            })
            .expect("send to the channel");

            let expected: Vec<_> = members
                .iter()
                .cycle()
                .take(members.len() + MAX_HANDOFFS)
                .cloned()
                .collect();
            assert_eq!(speakers, expected);
            let history = chat.history(&channel).expect("history");
            let turn = &history[before..];
            assert_eq!(turn[0].text, original);
            assert_eq!(turn.len(), 1 + expected.len() + 1);
            let notice = turn.last().expect("limit notice");
            assert_eq!(notice.author, Author::Error);
            assert!(notice.text.contains("Automatic @ handoff limit"));
            assert_eq!(
                heard
                    .0
                    .iter()
                    .filter(|event| *event == "message Error -")
                    .count(),
                1
            );
            assert!(
                heard
                    .0
                    .ends_with(&["message Error -".into(), "status idle -".into()])
            );
        }
    }

    #[test]
    fn a_chain_that_ends_under_the_limit_has_no_notice() {
        let root = TempDir::new().expect("temp dir");
        let chat = chat_in(root.path());
        let (channel, members) = two_bot_channel(&chat);
        let mut heard = Heard::default();
        let mut speakers = Vec::new();
        chat.send_with(&channel, "@Ada oi", &mut heard, |id, _, _| {
            speakers.push(id.to_owned());
            let text = if id == members[0] {
                "@Bento, e você?"
            } else {
                "Pronto."
            };
            ClaudeAnswer {
                ok: true,
                text: text.to_owned(),
                stopped: false,
            }
        })
        .expect("send to the channel");

        assert_eq!(speakers, members);
        assert!(!heard.0.iter().any(|event| event == "message Error -"));
    }

    /// Gives a bot's `crm` server the grant the person would give: `tool`, on the connection the bot has now.
    fn grant_crm(bots: &Path, sources: &ConfidentialSources, bot: &str, tool: &str) {
        let entry = json!({ "command": "crm" });
        bot_mcp::add(
            &bots.join(bot),
            &json!({ "mcpServers": { "crm": entry.clone() } }).to_string(),
        )
        .expect("the server is added");
        sources
            .grant(
                bot,
                "crm",
                &[tool.to_owned()],
                &connection_identity("crm", &entry),
            )
            .expect("granted");
    }

    /// A channel of two bots, Ada and Bento; Ada has a `crm` server, and the confidential sources are attached and
    /// empty. Returns the chat, the channel's id, the sources, the bots' folder and Ada's id.
    fn channel_with_ada_and_bento(
        root: &TempDir,
    ) -> (
        ChannelChat,
        String,
        Arc<ConfidentialSources>,
        PathBuf,
        String,
    ) {
        use crate::bots::bot_folder::NewBot;

        let (bots, channels) = (root.path().join("bots"), root.path().join("channels"));
        let make = |name: &str| {
            bot_folder::create(
                &bots,
                NewBot {
                    name: name.to_owned(),
                    color: "sky".to_owned(),
                    provider: "claude".to_owned(),
                    model: None,
                    instructions: "Responda.".to_owned(),
                    team: None,
                },
            )
            .expect("the bot is made")
            .id
        };
        let ada = make("Ada");
        let bento = make("Bento");
        bot_mcp::add(
            &bots.join(&ada),
            &json!({ "mcpServers": { "crm": { "command": "crm" } } }).to_string(),
        )
        .expect("the server is added");
        let sources = Arc::new(ConfidentialSources::new(
            root.path().join(mcp_confidential::FILE_NAME),
        ));
        let claude = ClaudeCli::new(bots.clone(), root.path().to_path_buf());
        claude.attach_confidential(Arc::clone(&sources));
        let channel = channel::create(
            &channels,
            &bots,
            NewChannel {
                name: "Teste".to_owned(),
                members: vec![ada.clone(), bento],
            },
        )
        .expect("the channel is made")
        .id;
        let chat = ChannelChat::new(bots.clone(), channels, Arc::new(claude));
        (chat, channel, sources, bots, ada)
    }

    #[test]
    fn a_confidential_bot_takes_no_part_in_a_channel_and_nothing_of_it_is_called_or_relayed() {
        let root = TempDir::new().expect("a temporary folder");
        let (chat, channel, sources, bots, ada) = channel_with_ada_and_bento(&root);
        grant_crm(&bots, &sources, &ada, "get_contact");

        let mut asked = Vec::new();
        chat.send_with(
            &channel,
            "@Ada, @Bento, sigam",
            &mut Heard::default(),
            |bot, prompt, _| {
                asked.push((bot.to_owned(), prompt.to_owned()));
                ClaudeAnswer {
                    ok: true,
                    text: "Oi!".to_owned(),
                    stopped: false,
                }
            },
        )
        .expect("the message is sent");

        assert_eq!(asked.len(), 1, "Ada is never asked; Bento is");
        assert_ne!(asked[0].0, ada);
        assert!(
            !asked[0].1.contains("get_contact"),
            "nothing of Ada's confidential source reaches what Bento reads"
        );
        let history = chat.history(&channel).expect("history");
        assert!(
            history.iter().any(|message| message.author == Author::Error
                && message.text.starts_with("Ada has confidential sources")),
            "the refusal is said in the channel"
        );
    }

    #[test]
    fn a_bot_that_takes_a_confidential_source_while_it_answers_has_its_answer_kept_out_of_the_channel()
     {
        let root = TempDir::new().expect("a temporary folder");
        let (chat, channel, sources, bots, _ada) = channel_with_ada_and_bento(&root);

        chat.send_with(
            &channel,
            "@Ada, responda",
            &mut Heard::default(),
            |bot, _, _| {
                // The person grants Ada a source while she answers: the answer must not reach the channel.
                grant_crm(&bots, &sources, bot, "get_contact");
                ClaudeAnswer {
                    ok: true,
                    text: "segredo da fonte".to_owned(),
                    stopped: false,
                }
            },
        )
        .expect("the message is sent");

        let history = chat.history(&channel).expect("history");
        assert!(
            !history
                .iter()
                .any(|message| message.text.contains("segredo da fonte")),
            "the answer is not kept in the channel"
        );
        assert!(history.iter().any(|message| message.author == Author::Error
            && message.text.starts_with("Ada has confidential sources")));
    }

    /// Runs the real Claude CLI with two members. Each answer comes in pieces, and a member's message is
    /// saved before the next member starts. It needs the CLI signed in, so it is ignored by default:
    /// `cargo test members_answer -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn members_answer_one_after_the_other_as_the_cli_writes_them() {
        use crate::bots::bot_folder::NewBot;

        let root = TempDir::new().expect("a temporary folder");
        let (bots, channels) = (root.path().join("bots"), root.path().join("channels"));
        let member = |name: &str| {
            bot_folder::create(
                &bots,
                NewBot {
                    name: name.to_owned(),
                    color: "sky".to_owned(),
                    provider: "claude".to_owned(),
                    model: None,
                    instructions: "Responda em uma frase curta, em português.".to_owned(),
                    team: None,
                },
            )
            .expect("the bot is made")
            .id
        };
        let members = vec![member("Ada"), member("Bento")];
        channel::create(
            &channels,
            &bots,
            NewChannel {
                name: "Teste".to_owned(),
                members,
            },
        )
        .expect("the channel is made");
        let chat = ChannelChat::new(bots.clone(), channels, attached_cli(bots, root.path()));

        let mut heard = Heard::default();
        chat.send_streaming("teste", "Olá, quem são vocês?", &mut heard)
            .expect("the message is sent");
        println!("{:#?}", heard.0);

        assert_eq!(heard.0.first().map(String::as_str), Some("message User -"));
        let answers: Vec<usize> = heard
            .0
            .iter()
            .enumerate()
            .filter(|(_, event)| event.starts_with("status answering"))
            .map(|(index, _)| index)
            .collect();
        if answers.len() == 2 {
            let first_saved = heard
                .0
                .iter()
                .position(|event| event.starts_with("message Bot"))
                .expect("the first member's message is saved");
            assert!(
                first_saved < answers[1],
                "the second member starts only after the first is saved"
            );
        }
        let pieces = heard
            .0
            .iter()
            .filter(|event| event.starts_with("text"))
            .count();
        assert!(pieces > 1, "an answer is written in more than one piece");
    }
}
