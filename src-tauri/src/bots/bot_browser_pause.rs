//! A bot's browser work paused while the person holds its tab, kept per thread, and how it may
//! resume. The decisions are pure: the caller reads the tab and passes what it saw, and this module
//! says what the pause is and what may happen next. Nothing here depends on a process id: a checkpoint
//! names the engine run it belongs to, and a new run means its tab is gone. A checkpoint keeps the
//! origin, the tab's host (never its path, query or fragment), the ids of the external actions the bot
//! sent, and its stage. It never keeps typed text, page text or a picture.

// The pause is wired into the bots' browser route and panel commands; some helpers remain for tests.
#![cfg_attr(not(test), allow(dead_code))]

use crate::unix_secs::UnixSecs;
use serde::{Deserialize, Serialize};
use specta::Type;

/// The most external actions one checkpoint remembers; past it the oldest are forgotten.
const MAX_ACTIONS: usize = 200;

/// Who holds the tab, as the browser says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum Control {
    Agent,
    Person,
}

/// Who owns the tab: a bot, or a worktree. Only a bot's tab can be used for a bot's pause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabOwner {
    Bot(String),
    Worktree,
    Personal,
}

/// Whose browser work this is: one bot, in one of its threads. A channel has several bots and no single
/// owner, so there is no constructor for one: a channel cannot hold a pause.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Origin {
    pub bot: String,
    pub thread: String,
}

impl Origin {
    /// The origin of a bot's thread. Both ids are checked the way the bots' folders check them, so an id
    /// can never name another folder.
    pub fn new(bot: &str, thread: &str) -> Result<Self, PauseError> {
        // A host's bot is `<bot>@<host>`; its conversations may be the `main` one.
        let host = bot.split_once('@');
        let valid = match host {
            Some((name, host)) => valid_bot(name) && valid_bot(host),
            None => valid_bot(bot),
        };
        if !valid {
            return Err(PauseError::InvalidOrigin);
        }
        if !valid_thread(thread) && !(host.is_some() && thread == "main") {
            return Err(PauseError::InvalidOrigin);
        }
        Ok(Self {
            bot: bot.to_owned(),
            thread: thread.to_owned(),
        })
    }
}

/// Where a pause stands. The stages a page id cannot survive (a closed tab, a new engine run, a lost
/// control) stay put until the person acts; the others follow the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    // The person holds the tab. The bot waits.
    Paused,
    // The person gave the tab back. The bot may resume after it has read the page again.
    Returned,
    // The person resumed the bot. Final: a resumed checkpoint is never resumed again.
    Resumed,
    // The person discarded the pause. Final.
    Discarded,
    // The tab was closed, so the page id is gone.
    TabClosed,
    // The engine started again, so the page id is gone with the run it belonged to.
    Restarted,
    // The tab is no longer the bot's tab for this thread, so the bot cannot act on it.
    ControlLost,
}

/// One pause of a bot's work in a thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Checkpoint {
    /// Names the pause; the caller makes it and it is checked like a folder name.
    pub id: String,
    pub origin: Origin,
    /// The tab, by its id in the engine run it belongs to.
    pub page: u32,
    /// The engine run the tab belongs to, as the caller names it. A different run means the page is gone.
    pub session: String,
    /// The tab's host when the pause began. Never its path, query or fragment.
    pub host: String,
    pub stage: Stage,
    /// The ids of the external actions the bot sent, written before each one was sent. Never what they carried.
    pub actions: Vec<String>,
    /// Whether the bot read the page since the person gave the tab back.
    pub read_since_return: bool,
    /// Seconds since the epoch, as the bots' files keep them.
    pub created: UnixSecs,
    pub updated: UnixSecs,
}

/// What the browser says about the tab now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    /// The tab still exists.
    pub page_open: bool,
    /// The engine run the tab belongs to now.
    pub session: String,
    pub control: Control,
    /// The tab is still owned by the bot and linked to this thread.
    pub still_agent_tab: bool,
}

/// What the person asked for. A bot has no value of this type: nothing it does resumes a pause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersonAction {
    /// Resume on the same tab, after the bot has read it since the person gave it back.
    Resume,
    /// Resume on a new tab, after the tab was closed or the engine restarted.
    ResumeOnNewTab { page: u32, session: String },
    /// Drop the pause. The bot does not continue this work.
    Discard,
}

/// What a resume allows the bot to do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resumption {
    /// The bot continues. `may_have_happened` are the external actions it sent before the pause: it must
    /// check their state with a fresh read, and never send them again.
    Continue { may_have_happened: Vec<String> },
    /// The pause was resumed before. Nothing is sent again; the bot reads the state it has.
    AlreadyResumed,
    /// The person dropped the pause. The bot does not continue this work.
    Dropped,
    /// The person moved the pause to a new tab. The bot reads that tab before it goes on.
    Rebound,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PauseError {
    #[error("the bot or thread is not an id Lynx keeps")]
    InvalidOrigin,
    #[error("the pause id is not one Lynx keeps")]
    InvalidId,
    #[error("the person still holds the tab")]
    StillHeldByPerson,
    #[error("the bot has not read the page since the person gave the tab back")]
    ReadFirst,
    #[error("the tab is gone: resume on a new tab")]
    TabGone,
    #[error("the tab is no longer the bot's agent tab")]
    ControlLost,
    #[error("the pause was discarded")]
    Discarded,
    #[error("there is no pause to resume")]
    NotPaused,
    #[error("that bot does not exist")]
    UnknownBot,
    #[error("that thread does not exist")]
    UnknownThread,
    #[error("the pause file does not read, so it is left as it is")]
    Corrupt,
    #[error("the pause file could not be read or written")]
    Io,
    #[error("too many browser actions are waiting for their result")]
    Full,
}

/// Opens a pause in a thread, unless one is still open there: a thread has one open pause at a time, and
/// asking again returns the one there is.
pub fn keep_or_open(existing: Option<Checkpoint>, opening: Checkpoint) -> Checkpoint {
    match existing {
        Some(open) if !is_final(open.stage) => open,
        _ => opening,
    }
}

/// Whether a pause is over: a resumed or a discarded one no longer holds the thread.
pub fn is_final(stage: Stage) -> bool {
    matches!(stage, Stage::Resumed | Stage::Discarded)
}

/// Opens a pause because the person took the tab the bot works in. The host is all the address
/// that is kept.
pub fn pause(
    origin: Origin,
    id: &str,
    page: u32,
    session: &str,
    host: &str,
    now: UnixSecs,
) -> Result<Checkpoint, PauseError> {
    if !valid_id(id) {
        return Err(PauseError::InvalidId);
    }
    Ok(Checkpoint {
        id: id.to_owned(),
        origin,
        page,
        session: session.to_owned(),
        host: host.to_owned(),
        stage: Stage::Paused,
        actions: Vec::new(),
        read_since_return: false,
        created: now,
        updated: now,
    })
}

/// Whether the tab may serve this origin: it is the bot's tab, and it is bound to the origin's thread.
/// A tab no thread has used yet is bound by its first use; `binding` is the thread it is bound to.
pub fn may_use(owner: &TabOwner, binding: Option<&str>, origin: &Origin) -> bool {
    let TabOwner::Bot(bot) = owner else {
        return false;
    };
    bot == &origin.bot && binding.is_none_or(|thread| thread == origin.thread)
}

/// Brings the checkpoint up to date with what the browser says. Sticky stages stay until the person acts.
pub fn assess(checkpoint: &Checkpoint, observed: &Observation, now: UnixSecs) -> Checkpoint {
    let mut next = checkpoint.clone();
    let sticky = matches!(
        checkpoint.stage,
        Stage::Resumed
            | Stage::Discarded
            | Stage::TabClosed
            | Stage::Restarted
            | Stage::ControlLost
    );
    if !sticky {
        next.stage = if !observed.page_open {
            Stage::TabClosed
        } else if observed.session != checkpoint.session {
            Stage::Restarted
        } else if !observed.still_agent_tab {
            Stage::ControlLost
        } else {
            match (checkpoint.stage, observed.control) {
                (Stage::Paused, Control::Agent) => {
                    next.read_since_return = false;
                    Stage::Returned
                }
                (Stage::Returned, Control::Person) => {
                    next.read_since_return = false;
                    Stage::Paused
                }
                (stage, _) => stage,
            }
        };
    }
    if next != *checkpoint {
        next.updated = now;
    }
    next
}

/// Records that the bot read the page. It counts only once the person gave the tab back.
pub fn record_read(checkpoint: &Checkpoint, now: UnixSecs) -> Checkpoint {
    let mut next = checkpoint.clone();
    if next.stage == Stage::Returned && !next.read_since_return {
        next.read_since_return = true;
        next.updated = now;
    }
    next
}

/// Whether the bot may send an external action now: only once, and the id is written before it is sent.
pub fn may_send(checkpoint: &Checkpoint, action: &str) -> bool {
    valid_id(action) && !checkpoint.actions.iter().any(|sent| sent == action)
}

/// Writes an action's id before it is sent. Its id is then never sent again, even if the app stops
/// before the answer comes back.
pub fn record_action(
    checkpoint: &Checkpoint,
    action: &str,
    now: UnixSecs,
) -> Result<Checkpoint, PauseError> {
    if !valid_id(action) {
        return Err(PauseError::InvalidId);
    }
    let mut next = checkpoint.clone();
    if !next.actions.iter().any(|sent| sent == action) {
        next.actions.push(action.to_owned());
        if next.actions.len() > MAX_ACTIONS {
            next.actions.remove(0);
        }
        next.updated = now;
    }
    Ok(next)
}

/// Applies the person's action. Only the person's action can resume: a resume needs the tab handed back,
/// a fresh read after the hand back, and the same engine run. A resumed pause resumes nothing twice.
pub fn resume(
    checkpoint: &Checkpoint,
    action: PersonAction,
    now: UnixSecs,
) -> Result<(Checkpoint, Resumption), PauseError> {
    match (checkpoint.stage, action) {
        (Stage::Resumed, _) => Ok((checkpoint.clone(), Resumption::AlreadyResumed)),
        (Stage::Discarded, _) => Err(PauseError::Discarded),
        (_, PersonAction::Discard) => {
            let mut next = checkpoint.clone();
            next.stage = Stage::Discarded;
            next.updated = now;
            Ok((next, Resumption::Dropped))
        }
        (Stage::Paused, _) => Err(PauseError::StillHeldByPerson),
        (Stage::ControlLost, _) => Err(PauseError::ControlLost),
        (Stage::TabClosed | Stage::Restarted, PersonAction::ResumeOnNewTab { page, session }) => {
            // The new tab is the pause's tab now; the bot reads it before it goes on.
            let mut next = checkpoint.clone();
            next.page = page;
            next.session = session;
            next.stage = Stage::Returned;
            next.read_since_return = false;
            next.updated = now;
            Ok((next, Resumption::Rebound))
        }
        (Stage::TabClosed | Stage::Restarted, _) => Err(PauseError::TabGone),
        (Stage::Returned, PersonAction::Resume) if !checkpoint.read_since_return => {
            Err(PauseError::ReadFirst)
        }
        (Stage::Returned, PersonAction::Resume) => {
            let mut next = checkpoint.clone();
            next.stage = Stage::Resumed;
            next.updated = now;
            let unfinished = checkpoint.actions.clone();
            Ok((
                next,
                Resumption::Continue {
                    may_have_happened: unfinished,
                },
            ))
        }
        (Stage::Returned, PersonAction::ResumeOnNewTab { .. }) => Err(PauseError::NotPaused),
    }
}

fn valid_bot(bot: &str) -> bool {
    !bot.is_empty()
        && bot.len() <= 64
        && bot
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// 32 lowercase hex digits, the same shape the bots' threads are named with.
fn valid_thread(thread: &str) -> bool {
    thread.len() == 32 && thread.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOT: &str = "ada";
    const THREAD: &str = "0123456789abcdef0123456789abcdef";
    const OTHER_THREAD: &str = "fedcba9876543210fedcba9876543210";
    const SESSION: &str = "run-1";

    fn origin() -> Origin {
        Origin::new(BOT, THREAD).unwrap()
    }

    fn paused() -> Checkpoint {
        pause(
            origin(),
            "pause-1",
            7,
            SESSION,
            "example.com",
            UnixSecs::new(10),
        )
        .unwrap()
    }

    fn observed(control: Control) -> Observation {
        Observation {
            page_open: true,
            session: SESSION.to_owned(),
            control,
            still_agent_tab: true,
        }
    }

    fn returned_and_read() -> Checkpoint {
        let back = assess(&paused(), &observed(Control::Agent), UnixSecs::new(20));
        record_read(&back, UnixSecs::new(21))
    }

    #[test]
    fn an_origin_is_a_bot_and_a_thread_and_nothing_else() {
        assert!(Origin::new(BOT, THREAD).is_ok());
        for (bot, thread) in [
            ("../ada", THREAD),
            ("", THREAD),
            ("Ada", THREAD),
            (BOT, "nao-e-um-id"),
            (BOT, &"A".repeat(32)),
        ] {
            assert_eq!(
                Origin::new(bot, thread),
                Err(PauseError::InvalidOrigin),
                "{bot} {thread}"
            );
        }
    }

    #[test]
    fn a_tab_serves_only_its_bot_and_only_the_thread_it_is_bound_to() {
        let own = TabOwner::Bot(BOT.to_owned());
        assert!(
            may_use(&own, None, &origin()),
            "an unbound tab takes its first thread"
        );
        assert!(may_use(&own, Some(THREAD), &origin()));
        assert!(
            !may_use(&own, Some(OTHER_THREAD), &origin()),
            "another thread cannot use it"
        );
        assert!(
            !may_use(&TabOwner::Bot("grace".to_owned()), None, &origin()),
            "another bot cannot"
        );
        assert!(
            !may_use(&TabOwner::Worktree, None, &origin()),
            "a worktree tab is never a bot's"
        );
    }

    #[test]
    fn the_pause_keeps_the_host_and_no_path_query_or_fragment() {
        let checkpoint = pause(
            origin(),
            "pause-1",
            7,
            SESSION,
            "example.com",
            UnixSecs::new(10),
        )
        .unwrap();
        let json = serde_json::to_string(&checkpoint).unwrap();
        assert!(json.contains("example.com"));
        for hidden in ["token", "/private", "?q="] {
            assert!(!json.contains(hidden), "{hidden} leaked: {json}");
        }
        assert_eq!(
            pause(origin(), "Not An Id", 7, SESSION, "x", UnixSecs::new(1)),
            Err(PauseError::InvalidId)
        );
    }

    #[test]
    fn the_person_holding_the_tab_keeps_the_bot_waiting_and_only_a_hand_back_returns_it() {
        let still = assess(&paused(), &observed(Control::Person), UnixSecs::new(11));
        assert_eq!(still.stage, Stage::Paused);
        let back = assess(&still, &observed(Control::Agent), UnixSecs::new(12));
        assert_eq!(back.stage, Stage::Returned);
        assert!(!back.read_since_return);
    }

    #[test]
    fn resuming_needs_the_person_a_hand_back_and_a_fresh_read() {
        let held = paused();
        assert_eq!(
            resume(&held, PersonAction::Resume, UnixSecs::new(30)).unwrap_err(),
            PauseError::StillHeldByPerson
        );

        let back = assess(&held, &observed(Control::Agent), UnixSecs::new(20));
        assert_eq!(
            resume(&back, PersonAction::Resume, UnixSecs::new(30)).unwrap_err(),
            PauseError::ReadFirst
        );

        let read = record_read(&back, UnixSecs::new(21));
        let (resumed, outcome) = resume(&read, PersonAction::Resume, UnixSecs::new(30)).unwrap();
        assert_eq!(resumed.stage, Stage::Resumed);
        assert_eq!(
            outcome,
            Resumption::Continue {
                may_have_happened: Vec::new()
            }
        );
    }

    #[test]
    fn a_resumed_pause_resumes_nothing_twice() {
        let (resumed, _) = resume(
            &returned_and_read(),
            PersonAction::Resume,
            UnixSecs::new(30),
        )
        .unwrap();
        let (again, outcome) = resume(&resumed, PersonAction::Resume, UnixSecs::new(31)).unwrap();
        assert_eq!(outcome, Resumption::AlreadyResumed);
        assert_eq!(again, resumed, "nothing changes on a second resume");
    }

    #[test]
    fn an_action_the_bot_sent_is_never_sent_again_and_is_reported_as_maybe_done() {
        let mut checkpoint = paused();
        assert!(may_send(&checkpoint, "send-invoice-1"));
        checkpoint = record_action(&checkpoint, "send-invoice-1", UnixSecs::new(15)).unwrap();
        assert!(
            !may_send(&checkpoint, "send-invoice-1"),
            "a sent action is not sent again"
        );
        checkpoint = assess(&checkpoint, &observed(Control::Agent), UnixSecs::new(20));
        let read = record_read(&checkpoint, UnixSecs::new(21));
        let (_, outcome) = resume(&read, PersonAction::Resume, UnixSecs::new(30)).unwrap();
        assert_eq!(
            outcome,
            Resumption::Continue {
                may_have_happened: vec!["send-invoice-1".to_owned()]
            },
            "the bot checks it with a fresh read, and does not send it again"
        );
    }

    #[test]
    fn a_closed_tab_or_a_new_engine_run_keeps_the_pause_until_the_person_acts() {
        let closed = assess(
            &paused(),
            &Observation {
                page_open: false,
                ..observed(Control::Agent)
            },
            UnixSecs::new(20),
        );
        assert_eq!(closed.stage, Stage::TabClosed);
        assert_eq!(
            resume(&closed, PersonAction::Resume, UnixSecs::new(21)).unwrap_err(),
            PauseError::TabGone
        );

        let restarted = assess(
            &paused(),
            &Observation {
                session: "run-2".to_owned(),
                ..observed(Control::Agent)
            },
            UnixSecs::new(20),
        );
        assert_eq!(
            restarted.stage,
            Stage::Restarted,
            "a new run does not reuse the old page id"
        );
        let moved = assess(&restarted, &observed(Control::Agent), UnixSecs::new(21));
        assert_eq!(
            moved.stage,
            Stage::Restarted,
            "the stage stays until the person acts"
        );
    }

    #[test]
    fn the_person_resumes_on_a_new_tab_and_the_bot_reads_it_before_going_on() {
        let closed = assess(
            &paused(),
            &Observation {
                page_open: false,
                ..observed(Control::Agent)
            },
            UnixSecs::new(20),
        );
        let (rebound, outcome) = resume(
            &closed,
            PersonAction::ResumeOnNewTab {
                page: 9,
                session: "run-2".to_owned(),
            },
            UnixSecs::new(21),
        )
        .unwrap();
        assert_eq!(outcome, Resumption::Rebound);
        assert_eq!(rebound.page, 9);
        assert_eq!(
            resume(&rebound, PersonAction::Resume, UnixSecs::new(22)).unwrap_err(),
            PauseError::ReadFirst,
            "the new tab must be read first"
        );
        let read = record_read(&rebound, UnixSecs::new(23));
        assert!(resume(&read, PersonAction::Resume, UnixSecs::new(24)).is_ok());
    }

    #[test]
    fn a_tab_that_is_no_longer_the_bots_loses_the_control_until_the_person_acts() {
        let lost = assess(
            &paused(),
            &Observation {
                still_agent_tab: false,
                ..observed(Control::Agent)
            },
            UnixSecs::new(20),
        );
        assert_eq!(lost.stage, Stage::ControlLost);
        assert_eq!(
            resume(&lost, PersonAction::Resume, UnixSecs::new(21)).unwrap_err(),
            PauseError::ControlLost
        );
    }

    #[test]
    fn a_discarded_pause_is_final() {
        let (discarded, _) = match resume(&paused(), PersonAction::Discard, UnixSecs::new(20)) {
            Ok(done) => done,
            Err(error) => panic!("discarding is always allowed: {error}"),
        };
        assert_eq!(discarded.stage, Stage::Discarded);
        assert_eq!(
            resume(&discarded, PersonAction::Resume, UnixSecs::new(21)).unwrap_err(),
            PauseError::Discarded
        );
    }

    #[test]
    fn a_thread_keeps_one_open_pause_and_asking_again_returns_it() {
        let open = paused();
        let again = pause(
            origin(),
            "pause-2",
            8,
            SESSION,
            "other.example",
            UnixSecs::new(40),
        )
        .unwrap();
        assert_eq!(keep_or_open(Some(open.clone()), again.clone()), open);
        assert_eq!(keep_or_open(None, again.clone()), again);

        let (resumed, _) = resume(
            &returned_and_read(),
            PersonAction::Resume,
            UnixSecs::new(30),
        )
        .unwrap();
        assert!(is_final(resumed.stage));
        assert_eq!(
            keep_or_open(Some(resumed), again.clone()),
            again,
            "a finished pause is replaced"
        );
        assert!(!is_final(Stage::Paused));
    }

    #[test]
    fn the_bot_cannot_keep_more_than_the_limit_of_actions() {
        let mut checkpoint = paused();
        for n in 0..(MAX_ACTIONS + 5) {
            checkpoint = record_action(&checkpoint, &format!("a-{n}"), UnixSecs::new(15)).unwrap();
        }
        assert_eq!(checkpoint.actions.len(), MAX_ACTIONS);
        assert_eq!(checkpoint.actions.first().map(String::as_str), Some("a-5"));
    }
}
