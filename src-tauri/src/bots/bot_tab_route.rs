//! The route a bot's thread takes to its browser tab, and the person's actions on it. A tab is linked to one
//! thread of its bot, expressly, the first time that thread uses it. Another thread gets an explicit refusal,
//! and may use another tab only after the person authorizes it while no call is running on that tab.
//!
//! Every tool call goes through `run_tool`, and the checks that matter (who owns the tab, which thread it is
//! linked to, who holds it, and whether this call may go out) run under the tab's own lock, in the same
//! step as the call. A call the person holds is not run: the thread's work is paused, and the pause is kept
//! on disk. A mutating call is written to the thread's ledger before it goes out, so a call whose result
//! never came back is `unknown` and is never repeated by Lynx; the person says what happened.
//!
//! Nothing here registers commands or touches the router: the origin comes from the session the bot's
//! process was started with, and a session that is not a bot thread's gets no tab at all.

// The routes are not registered with IPC or the bots' router yet; that wiring comes in the integration window.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the routes are not registered with IPC or the bots' router yet"
    )
)]

use crate::unix_secs::UnixSecs;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use lynx_browser_protocol::message::PageId;
use serde_json::Value;
use url::Url;

use super::bot_browser_pause::{
    self as pause, Checkpoint, Control, Observation, Origin, PauseError, PersonAction, Resumption,
    Stage, TabOwner,
};
use super::bot_browser_pause_store as store;
use super::bot_tab_effects::{self as effects, Begin, Outcome};
use super::conversation_key::SessionKey;
use crate::browser::{
    AgentBrowser, BrowserService, Caller, Holder, PageOwner, ToolFailure, ToolOutput,
};

/// One lock for every pause and ledger operation. Each file is read and written as one step, so two callers
/// never open two pauses in one thread, nor send one action twice. It is taken inside a tab's own lock, and
/// nothing takes a tab's lock while holding this one.
static PAUSE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RouteError {
    #[error("this session is not a bot thread's, so it has no browser tab")]
    Denied,
    #[error("that tab is not this bot's")]
    NotThisBotsTab,
    #[error("that tab is linked to another thread of this bot")]
    LinkedToOtherThread,
    #[error("the tab is not linked to this thread")]
    NotLinked,
    #[error("this thread has no browser tab; the person can link one to it")]
    NoTab,
    #[error("the person does not hold the tab")]
    NotHeldByPerson,
    #[error("the person is using the tab; the bot waits")]
    HeldByPerson,
    #[error("the person has not resumed this browser work yet")]
    NotResumed,
    #[error("a call is running on that tab, so it cannot be given to another thread now")]
    Busy,
    #[error(
        "that action's result is unknown: the person says whether it happened before it is tried again"
    )]
    UnknownResult,
    #[error("that action has no unknown result to settle")]
    NoUnknownResult,
    #[error("that action already happened; it is not sent again")]
    AlreadyDone,
    #[error("the person holds this tab, so this browser work is paused until they resume it")]
    Diverted(Box<Checkpoint>),
    #[error(transparent)]
    Pause(#[from] PauseError),
}

/// What the person asked, from the UI. A new tab's engine run is named by the service, never by the request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersonRequest {
    Resume,
    LinkNewTab { page: PageId },
    Discard,
}

/// The origin of a bot's call, from the session its process was started with. A session that is not a bot
/// thread's, or whose thread is not a thread Lynx keeps, has no origin, and so no tab.
pub fn origin_of_call(session: Option<&str>) -> Result<Origin, RouteError> {
    let session: SessionKey = session
        .ok_or(RouteError::Denied)?
        .parse()
        .map_err(|_| RouteError::Denied)?;
    let SessionKey::Thread { bot, thread } = session else {
        return Err(RouteError::Denied);
    };
    Origin::new(&bot, &thread).map_err(|_| RouteError::Denied)
}

/// The tab's owner, as the pause knows owners.
fn tab_owner(owner: &PageOwner) -> TabOwner {
    match owner {
        PageOwner::Bot { id } => TabOwner::Bot(id.clone()),
        PageOwner::Workspace { .. } => TabOwner::Worktree,
        PageOwner::Personal => TabOwner::Personal,
    }
}

fn guard() -> MutexGuard<'static, ()> {
    PAUSE_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The host of an address: never its path, query or fragment.
fn host_of(address: &str) -> String {
    Url::parse(address)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Whether a tool changes the page: such a call goes through the thread's ledger, and reads do not.
pub fn is_mutating(tool: &str) -> bool {
    matches!(
        tool,
        "browser_navigate"
            | "browser_history"
            | "browser_click"
            | "browser_type"
            | "browser_press_key"
            | "browser_select_option"
    )
}

/// Links a tab to the thread that uses it, the first time. Refuses a worktree's tab, another bot's tab, and
/// a tab another thread already uses.
pub fn link(service: &BrowserService, page: PageId, origin: &Origin) -> Result<(), RouteError> {
    let _guard = guard();
    link_locked(service, page, origin)
}

fn link_locked(service: &BrowserService, page: PageId, origin: &Origin) -> Result<(), RouteError> {
    let owner = service.owner_of(page).ok_or(RouteError::NoTab)?;
    let binding = service.thread_of(page);
    if !pause::may_use(&tab_owner(&owner), binding.as_deref(), origin) {
        let ours = tab_owner(&owner) == TabOwner::Bot(origin.bot.clone());
        return Err(if ours {
            RouteError::LinkedToOtherThread
        } else {
            RouteError::NotThisBotsTab
        });
    }
    service
        .bind_thread(page, &origin.thread)
        .map_err(|_| RouteError::LinkedToOtherThread)
}

/// The person authorizes a thread to use a tab of the bot, when no call is running on it. A tab already
/// linked to another thread is refused, as it is for any link.
pub fn authorize_tab(
    service: &BrowserService,
    page: PageId,
    origin: &Origin,
) -> Result<(), RouteError> {
    let _guard = guard();
    if service.tab_is_busy(page) {
        return Err(RouteError::Busy);
    }
    link_locked(service, page, origin)
}

/// The tab this thread uses: the bot's agent tab when it is this thread's, otherwise a tab the person linked
/// to this thread.
pub fn tab_for_thread(service: &BrowserService, origin: &Origin) -> Option<PageId> {
    let owner = PageOwner::Bot {
        id: origin.bot.clone(),
    };
    let linked = service.linked_pages(&owner, &origin.thread);
    let agent = service.agent_page_of(&owner);
    match agent {
        Some(page) if linked.contains(&page) => Some(page),
        _ => linked.first().copied(),
    }
}

/// What the browser says about a pause's tab now: whether it is open, which engine run it belongs to, who
/// holds it, and whether it is still this bot's tab for this thread.
pub fn observe(service: &BrowserService, checkpoint: &Checkpoint) -> Observation {
    let owner = PageOwner::Bot {
        id: checkpoint.origin.bot.clone(),
    };
    Observation {
        page_open: service.page_info(checkpoint.page).is_some(),
        session: service.engine_run(),
        control: match service.holder_of(checkpoint.page) {
            Holder::Agent => Control::Agent,
            Holder::Person => Control::Person,
        },
        still_agent_tab: service.agent_page_of(&owner) == Some(checkpoint.page)
            && service.thread_of(checkpoint.page).as_deref()
                == Some(checkpoint.origin.thread.as_str()),
    }
}

/// Reads the pause and brings it up to date with the browser. Callers hold the lock.
fn refresh_locked(
    service: &BrowserService,
    bots_dir: &Path,
    origin: &Origin,
    now: UnixSecs,
) -> Result<Option<Checkpoint>, RouteError> {
    let Some(current) = store::read(bots_dir, origin)? else {
        return Ok(None);
    };
    let next = pause::assess(&current, &observe(service, &current), now);
    if next != current {
        store::write(bots_dir, &next)?;
    }
    Ok(Some(next))
}

/// The thread's pause as the browser now shows it, after a restart, a closed tab or a lost control.
pub fn read_state(
    service: &BrowserService,
    bots_dir: &Path,
    origin: &Origin,
    now: UnixSecs,
) -> Result<Option<Checkpoint>, RouteError> {
    let _guard = guard();
    refresh_locked(service, bots_dir, origin, now)
}

/// Opens a pause because the person holds the thread's tab. `sent_before` are the actions whose results are
/// unknown: they are written so they are never sent again. An open pause in the thread is kept and returned.
pub fn open_pause(
    service: &BrowserService,
    bots_dir: &Path,
    origin: &Origin,
    page: PageId,
    id: &str,
    sent_before: &[String],
    now: UnixSecs,
) -> Result<Checkpoint, RouteError> {
    let _guard = guard();
    open_pause_locked(service, bots_dir, origin, page, id, sent_before, now)
}

fn open_pause_locked(
    service: &BrowserService,
    bots_dir: &Path,
    origin: &Origin,
    page: PageId,
    id: &str,
    sent_before: &[String],
    now: UnixSecs,
) -> Result<Checkpoint, RouteError> {
    if service.owner_of(page)
        != Some(PageOwner::Bot {
            id: origin.bot.clone(),
        })
    {
        return Err(RouteError::NotThisBotsTab);
    }
    if service.thread_of(page).as_deref() != Some(origin.thread.as_str()) {
        return Err(RouteError::NotLinked);
    }
    if service.holder_of(page) != Holder::Person {
        return Err(RouteError::NotHeldByPerson);
    }
    let host = host_of(&service.state_of(page).url);
    let mut opening = pause::pause(origin.clone(), id, page, &service.engine_run(), &host, now)?;
    for action in sent_before {
        opening = pause::record_action(&opening, action, now)?;
    }
    let existing = refresh_locked(service, bots_dir, origin, now)?;
    let kept = pause::keep_or_open(existing, opening);
    store::write(bots_dir, &kept)?;
    Ok(kept)
}

/// The bot read the page. That counts only once the person gave the tab back, and it is what a resume needs.
pub fn bot_read(
    service: &BrowserService,
    bots_dir: &Path,
    origin: &Origin,
    now: UnixSecs,
) -> Result<Option<Checkpoint>, RouteError> {
    let _guard = guard();
    record_read_locked(service, bots_dir, origin, now)
}

fn record_read_locked(
    service: &BrowserService,
    bots_dir: &Path,
    origin: &Origin,
    now: UnixSecs,
) -> Result<Option<Checkpoint>, RouteError> {
    let Some(current) = refresh_locked(service, bots_dir, origin, now)? else {
        return Ok(None);
    };
    let next = pause::record_read(&current, now);
    if next != current {
        store::write(bots_dir, &next)?;
    }
    Ok(Some(next))
}

/// Checks, under the tab's lock and before a call goes out, that the thread may act on this tab now. A call
/// the person holds the tab against diverts into the pause, which is kept on disk and not run. A mutating
/// call is written to the ledger here, so it is never sent twice.
fn gate_locked(
    service: &BrowserService,
    bots_dir: &Path,
    origin: &Origin,
    page: PageId,
    call_id: &str,
    tool: &str,
    now: UnixSecs,
) -> Result<(), RouteError> {
    let _guard = guard();
    if service.owner_of(page)
        != Some(PageOwner::Bot {
            id: origin.bot.clone(),
        })
    {
        return Err(RouteError::NotThisBotsTab);
    }
    if service.thread_of(page).as_deref() != Some(origin.thread.as_str()) {
        return Err(RouteError::NotLinked);
    }
    let mut ledger = effects::read(bots_dir, origin)?;
    ledger.settle();
    if service.holder_of(page) == Holder::Person {
        effects::write(bots_dir, origin, &ledger)?;
        let pause_id = format!("pause-{page}-{}", now.get());
        let paused = open_pause_locked(
            service,
            bots_dir,
            origin,
            page,
            &pause_id,
            &ledger.unfinished(),
            now,
        )?;
        return Err(RouteError::Diverted(Box::new(paused)));
    }
    let mutating = is_mutating(tool);
    if let Some(current) = refresh_locked(service, bots_dir, origin, now)? {
        match current.stage {
            Stage::Resumed => {}
            Stage::Paused => return Err(RouteError::HeldByPerson),
            Stage::Returned if mutating => return Err(RouteError::NotResumed),
            Stage::Returned => {}
            Stage::TabClosed | Stage::Restarted => return Err(PauseError::TabGone.into()),
            Stage::ControlLost => return Err(PauseError::ControlLost.into()),
            Stage::Discarded => return Err(PauseError::Discarded.into()),
        }
    }
    if mutating {
        let begin = ledger.begin(call_id, tool)?;
        effects::write(bots_dir, origin, &ledger)?;
        match begin {
            Begin::Send => {}
            Begin::Done => return Err(RouteError::AlreadyDone),
            Begin::Unknown => return Err(RouteError::UnknownResult),
        }
    } else {
        effects::write(bots_dir, origin, &ledger)?;
    }
    Ok(())
}

/// Records what a call did, under the same lock as the call. A mutating call's result is written to the
/// ledger; a read that succeeded counts as the bot's read, once the person gave the tab back.
fn finish_locked(
    service: &BrowserService,
    bots_dir: &Path,
    origin: &Origin,
    call_id: &str,
    tool: &str,
    outcome: &Result<ToolOutput, ToolFailure>,
    now: UnixSecs,
) -> Result<(), RouteError> {
    let _guard = guard();
    if is_mutating(tool) {
        let mut ledger = effects::read(bots_dir, origin)?;
        let result = match outcome {
            Ok(_) => Outcome::Done,
            // Refused before the page acted, so the action did not go out.
            Err(
                ToolFailure::Refused(_)
                | ToolFailure::UnknownRef(_)
                | ToolFailure::ElementGone
                | ToolFailure::BadArguments(_)
                | ToolFailure::UnknownTool(_),
            ) => Outcome::Refused,
            Err(_) => Outcome::Unknown,
        };
        ledger.finish(call_id, result);
        effects::write(bots_dir, origin, &ledger)?;
    } else if outcome.is_ok() {
        record_read_locked(service, bots_dir, origin, now)?;
    }
    Ok(())
}

/// Runs one tool for a bot thread on the thread's own tab. The origin must come from the session; a thread
/// with no tab, or a tab the thread does not own, gets nothing run. The checks run under the tab's lock, in
/// the same step as the call.
#[expect(
    clippy::too_many_arguments,
    reason = "a call names its origin, its id, the tool and its clock"
)]
pub fn run_tool(
    agent: &AgentBrowser,
    caller: &Caller,
    bots_dir: &Path,
    origin: &Origin,
    call_id: &str,
    name: &str,
    arguments: &Value,
    now: UnixSecs,
) -> Result<ToolOutput, ToolFailure> {
    let service = agent.service();
    let page = tab_for_thread(service, origin)
        .ok_or_else(|| ToolFailure::Failed(RouteError::NoTab.to_string()))?;
    agent.call_on_page(
        caller,
        page,
        name,
        arguments,
        |service, page| {
            gate_locked(service, bots_dir, origin, page, call_id, name, now).map_err(refusal_of)
        },
        |outcome| {
            // Recording what the call did is not the bot's to refuse; a write failure is reported to the log.
            let _ = finish_locked(service, bots_dir, origin, call_id, name, outcome, now);
        },
    )
}

/// What the bot is told when a call is not run. A paused work says so, with the state to wait on.
fn refusal_of(error: RouteError) -> ToolFailure {
    ToolFailure::Failed(match error {
        RouteError::Diverted(paused) => paused_note(&paused),
        other => other.to_string(),
    })
}

/// The text the bot reads when the person holds the tab: nothing was sent, and the work waits for them.
pub fn paused_note(checkpoint: &Checkpoint) -> String {
    format!(
        "The person holds this tab, so your browser work on {} is paused. Nothing was sent. Wait until the person resumes it, then read the page again before you act.",
        checkpoint.host
    )
}

/// The person says what happened to an action whose result was unknown. Only then may the bot try it again.
pub fn settle_effect(
    bots_dir: &Path,
    origin: &Origin,
    call_id: &str,
    happened: bool,
) -> Result<(), RouteError> {
    let _guard = guard();
    let mut ledger = effects::read(bots_dir, origin)?;
    if !ledger.settle_by_person(call_id, happened) {
        return Err(RouteError::NoUnknownResult);
    }
    effects::write(bots_dir, origin, &ledger)?;
    Ok(())
}

/// The actions of a thread whose result is unknown or still pending, for the person to see and settle.
pub fn unfinished_effects(bots_dir: &Path, origin: &Origin) -> Result<Vec<String>, RouteError> {
    let _guard = guard();
    let mut ledger = effects::read(bots_dir, origin)?;
    ledger.settle();
    Ok(ledger.unfinished())
}

/// The person acts on a paused thread. The request is checked against the browser as it is now; a new tab
/// is linked to this thread before the pause moves to it, and the run is the service's own.
pub fn person_acts(
    service: &BrowserService,
    bots_dir: &Path,
    origin: &Origin,
    request: PersonRequest,
    now: UnixSecs,
) -> Result<(Checkpoint, Resumption), RouteError> {
    let _guard = guard();
    let current = refresh_locked(service, bots_dir, origin, now)?.ok_or(PauseError::NotPaused)?;
    let action = match &request {
        PersonRequest::Resume => PersonAction::Resume,
        PersonRequest::Discard => PersonAction::Discard,
        PersonRequest::LinkNewTab { page } => PersonAction::ResumeOnNewTab {
            page: *page,
            session: service.engine_run(),
        },
    };
    let (next, outcome) = pause::resume(&current, action, now)?;
    if let PersonRequest::LinkNewTab { page } = request {
        link_locked(service, page, origin)?;
    }
    store::write(bots_dir, &next)?;
    Ok((next, outcome))
}

/// The text the bot's flow reads after the person acted: the state to work from, and the actions whose
/// results are unknown. It repeats no action and carries nothing the person typed.
pub fn note_for_bot(outcome: &Resumption, checkpoint: &Checkpoint) -> String {
    let host = &checkpoint.host;
    match outcome {
        Resumption::Continue { may_have_happened } if may_have_happened.is_empty() => {
            format!("The person resumed your browser work on {host}. Read the page before you act.")
        }
        Resumption::Continue { may_have_happened } => format!(
            "The person resumed your browser work on {host}. These actions were sent before the pause and their results are unknown: check their state with a fresh read, and do not send them again: {}. Read the page before you act.",
            may_have_happened.join(", ")
        ),
        Resumption::AlreadyResumed => {
            "This browser work was already resumed. Nothing is sent again; work from the page as it is now."
                .to_owned()
        }
        Resumption::Dropped => {
            "The person dropped this browser work. Do not continue it.".to_owned()
        }
        Resumption::Rebound => {
            format!("The person linked a new tab to this browser work on {host}. Read it before you act.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::bot_folder::BotFolder;
    use crate::bots::bot_tab_effects::EffectState;
    use crate::bots::bot_thread;
    use crate::browser::{
        AgentBrowser, AgentBrowserAccess, AgentBrowserActivity, AgentBrowserPolicy, BrowserEvents,
        BrowserState, Frame, FrameSink,
    };
    use std::sync::Arc;

    /// Nothing listens and nothing draws: the route's state is read from the service alone.
    struct Quiet;

    impl BrowserEvents for Quiet {
        fn state_changed(&self, _state: &BrowserState) {}
    }

    impl FrameSink for Quiet {
        fn frame(&self, _page: PageId, _frame: Frame) {}
    }

    struct Allow;

    impl AgentBrowserPolicy for Allow {
        fn access(&self) -> AgentBrowserAccess {
            AgentBrowserAccess::Full
        }
        fn allowed_sites(&self) -> Vec<String> {
            Vec::new()
        }
    }

    struct Silent;

    impl AgentBrowserActivity for Silent {
        fn used(&self, _agent: &str, _page: PageId, _tool: &str, _summary: &str) {}
    }

    const URL: &str = "https://example.com/private?token=secret";

    struct World {
        home: tempfile::TempDir,
        bots: std::path::PathBuf,
        service: Arc<BrowserService>,
        thread_a: Origin,
        thread_b: Origin,
    }

    fn world() -> World {
        let root = tempfile::tempdir().unwrap();
        let bots = root.path().join("bots");
        BotFolder::open(&bots, "ada").expect("the bot exists");
        let bot_dir = bots.join("ada");
        let a = bot_thread::create(&bot_dir).unwrap().id;
        let b = bot_thread::create(&bot_dir).unwrap().id;
        World {
            thread_a: Origin::new("ada", &a).unwrap(),
            thread_b: Origin::new("ada", &b).unwrap(),
            service: service(&root),
            bots,
            home: root,
        }
    }

    fn service(home: &tempfile::TempDir) -> Arc<BrowserService> {
        Arc::new(BrowserService::new(
            home.path().to_path_buf(),
            Arc::new(Quiet),
            Arc::new(Quiet),
        ))
    }

    fn agent(w: &World) -> AgentBrowser {
        AgentBrowser::new(Arc::clone(&w.service), Arc::new(Allow), Arc::new(Silent))
    }

    fn caller(thread: &Origin) -> Caller {
        Caller {
            session: format!("bot:{}:{}", thread.bot, thread.thread),
            harness: "claude".to_owned(),
            name: "Claude Code".to_owned(),
        }
    }

    fn bot(id: &str) -> PageOwner {
        PageOwner::Bot { id: id.to_owned() }
    }

    /// The bot's agent tab, linked to `origin`'s thread, with the person not holding it yet.
    fn linked_tab(w: &World, origin: &Origin) -> PageId {
        let page = w.service.put_test_page(bot(&origin.bot), URL);
        w.service.assign_agent_page(page).unwrap();
        link(&w.service, page, origin).unwrap();
        page
    }

    fn open(w: &World, origin: &Origin, page: PageId, id: &str) -> Result<Checkpoint, RouteError> {
        open_pause(
            &w.service,
            &w.bots,
            origin,
            page,
            id,
            &[],
            UnixSecs::new(10),
        )
    }

    /// Runs a navigation on the thread's tab: a mutating call that reaches the engine, which is not running here.
    fn navigate(w: &World, origin: &Origin, call_id: &str) -> Result<ToolOutput, ToolFailure> {
        run_tool(
            &agent(w),
            &caller(origin),
            &w.bots,
            origin,
            call_id,
            "browser_navigate",
            &serde_json::json!({ "url": "https://example.org/" }),
            UnixSecs::new(40),
        )
    }

    fn failed_text(result: Result<ToolOutput, ToolFailure>) -> String {
        match result {
            Err(error) => error.to_string(),
            Ok(_) => panic!("the call was expected to be refused"),
        }
    }

    #[test]
    fn a_session_that_is_not_a_bot_thread_has_no_origin_and_so_no_tab() {
        let thread = "0123456789abcdef0123456789abcdef";
        assert_eq!(origin_of_call(None), Err(RouteError::Denied), "no session");
        assert_eq!(
            origin_of_call(Some("terminal-7")),
            Err(RouteError::Denied),
            "a terminal"
        );
        assert_eq!(
            origin_of_call(Some("ch-team")),
            Err(RouteError::Denied),
            "a channel"
        );
        assert_eq!(
            origin_of_call(Some("bot:ada:turn")),
            Err(RouteError::Denied),
            "a label that is no thread"
        );
        let own = format!("bot:ada:{thread}");
        assert_eq!(
            origin_of_call(Some(own.as_str())),
            Ok(Origin::new("ada", thread).unwrap())
        );
    }

    #[test]
    fn a_tab_is_linked_to_the_one_thread_that_uses_it_and_no_other() {
        let w = world();
        let page = w.service.put_test_page(bot("ada"), URL);
        w.service.assign_agent_page(page).unwrap();

        link(&w.service, page, &w.thread_a).unwrap();
        assert_eq!(tab_for_thread(&w.service, &w.thread_a), Some(page));
        assert_eq!(tab_for_thread(&w.service, &w.thread_b), None);
        assert_eq!(
            link(&w.service, page, &w.thread_b),
            Err(RouteError::LinkedToOtherThread)
        );
        link(&w.service, page, &w.thread_a).expect("the same thread may use it again");
    }

    #[test]
    fn a_worktree_tab_and_another_bots_tab_are_never_linked_to_this_bot() {
        let w = world();
        let worktree = w.service.put_test_page(
            PageOwner::Workspace {
                worktree_path: "/work/a".to_owned(),
            },
            URL,
        );
        w.service.assign_agent_page(worktree).unwrap();
        assert_eq!(
            link(&w.service, worktree, &w.thread_a),
            Err(RouteError::NotThisBotsTab)
        );

        let ours = linked_tab(&w, &w.thread_a);
        let grace = Origin::new("grace", w.thread_a.thread.as_str()).unwrap();
        assert_eq!(
            link(&w.service, ours, &grace),
            Err(RouteError::NotThisBotsTab)
        );
    }

    #[test]
    fn another_thread_is_refused_until_the_person_authorizes_a_free_tab_for_it() {
        let w = world();
        let agent_tab = linked_tab(&w, &w.thread_a);
        assert_eq!(
            navigate(&w, &w.thread_b, "b-1").unwrap_err().to_string(),
            RouteError::NoTab.to_string(),
            "thread B gets no tab of thread A's"
        );

        let other = w.service.put_test_page(bot("ada"), "https://example.org/");
        assert_eq!(
            authorize_tab(&w.service, agent_tab, &w.thread_b),
            Err(RouteError::LinkedToOtherThread),
            "the person cannot hand over a tab that is linked"
        );
        authorize_tab(&w.service, other, &w.thread_b).unwrap();
        assert_eq!(tab_for_thread(&w.service, &w.thread_b), Some(other));
        assert_eq!(
            tab_for_thread(&w.service, &w.thread_a),
            Some(agent_tab),
            "A keeps its own"
        );
    }

    #[test]
    fn a_tab_with_a_call_running_on_it_is_not_given_to_another_thread() {
        let w = world();
        let page = w.service.put_test_page(bot("ada"), URL);
        w.service.assign_agent_page(page).unwrap();
        let turn = w.service.turn_of(page).unwrap();
        let _running = turn.lock().unwrap();
        assert_eq!(
            authorize_tab(&w.service, page, &w.thread_b),
            Err(RouteError::Busy)
        );
    }

    #[test]
    fn the_person_holding_the_tab_diverts_the_call_into_a_pause_and_nothing_runs() {
        let w = world();
        let page = linked_tab(&w, &w.thread_a);
        // The call is in the middle of the tab's lock when the person takes the tab.
        let turn = w.service.turn_of(page).unwrap();
        let running = turn.lock().unwrap();
        let (outcome, taken) = std::thread::scope(|scope| {
            let call = scope.spawn(|| navigate(&w, &w.thread_a, "call-1"));
            let take = scope.spawn(|| w.service.take_control(page));
            // The lock is released only once the person holds the tab, so the call meets the hold, not the tab.
            let started = std::time::Instant::now();
            while w.service.holder_of(page) != Holder::Person && started.elapsed().as_secs() < 5 {
                std::thread::yield_now();
            }
            assert_eq!(
                w.service.holder_of(page),
                Holder::Person,
                "the person took the tab"
            );
            drop(running);
            (call.join().unwrap(), take.join().unwrap())
        });
        taken.unwrap();

        let text = failed_text(outcome);
        assert!(text.contains("paused") || text.contains("holds"), "{text}");
        assert!(
            read_state(&w.service, &w.bots, &w.thread_a, UnixSecs::new(41))
                .unwrap()
                .is_some(),
            "the pause is kept on disk"
        );
        let ledger = effects::read(&w.bots, &w.thread_a).unwrap();
        assert!(
            ledger.entries.is_empty(),
            "the diverted call was never written as sent"
        );
    }

    #[test]
    fn a_call_after_the_hand_back_waits_for_the_resume_and_reads_do_not_send_anything() {
        let w = world();
        let page = linked_tab(&w, &w.thread_a);
        w.service.take_control(page).unwrap();
        open(&w, &w.thread_a, page, "pause-1").unwrap();
        w.service.hand_back(page).unwrap();

        assert!(failed_text(navigate(&w, &w.thread_a, "call-2")).contains("resumed"));
        let read = run_tool(
            &agent(&w),
            &caller(&w.thread_a),
            &w.bots,
            &w.thread_a,
            "read-1",
            "browser_console",
            &serde_json::json!({}),
            UnixSecs::new(41),
        );
        assert!(
            read.is_ok(),
            "reading the console is allowed once the person gave the tab back"
        );
        assert!(
            effects::read(&w.bots, &w.thread_a)
                .unwrap()
                .entries
                .is_empty(),
            "a read is not ledgered"
        );
        assert!(
            store::read(&w.bots, &w.thread_a)
                .unwrap()
                .unwrap()
                .read_since_return,
            "the read counts"
        );
    }

    #[test]
    fn a_result_that_never_came_back_is_unknown_recoverable_and_not_sent_again() {
        let w = world();
        linked_tab(&w, &w.thread_a);
        // No engine runs here, so the navigation's result never comes back: it may or may not have happened.
        let first = navigate(&w, &w.thread_a, "call-1");
        assert!(first.is_err());
        let ledger = effects::read(&w.bots, &w.thread_a).unwrap();
        assert_eq!(ledger.entries[0].state, EffectState::Unknown);

        let again = failed_text(navigate(&w, &w.thread_a, "call-1"));
        assert!(again.contains("unknown"), "{again}");
        assert_eq!(
            unfinished_effects(&w.bots, &w.thread_a).unwrap(),
            vec!["call-1".to_owned()]
        );

        settle_effect(&w.bots, &w.thread_a, "call-1", true).unwrap();
        assert!(
            failed_text(navigate(&w, &w.thread_a, "call-1")).contains("already"),
            "done is not sent again"
        );
        assert_eq!(
            settle_effect(&w.bots, &w.thread_a, "call-9", true),
            Err(RouteError::NoUnknownResult)
        );
    }

    #[test]
    fn a_resumed_pause_hands_the_bot_the_unknown_results_and_sends_nothing_again() {
        let w = world();
        let page = linked_tab(&w, &w.thread_a);
        assert!(navigate(&w, &w.thread_a, "call-1").is_err());
        w.service.take_control(page).unwrap();
        let held = failed_text(navigate(&w, &w.thread_a, "call-2"));
        assert!(held.contains("paused") || held.contains("holds"), "{held}");
        let paused = read_state(&w.service, &w.bots, &w.thread_a, UnixSecs::new(42))
            .unwrap()
            .unwrap();
        assert_eq!(
            paused.actions,
            vec!["call-1".to_owned()],
            "the unknown result is in the pause"
        );

        w.service.hand_back(page).unwrap();
        bot_read(&w.service, &w.bots, &w.thread_a, UnixSecs::new(43)).unwrap();
        let (resumed, outcome) = person_acts(
            &w.service,
            &w.bots,
            &w.thread_a,
            PersonRequest::Resume,
            UnixSecs::new(44),
        )
        .unwrap();
        assert_eq!(
            outcome,
            Resumption::Continue {
                may_have_happened: vec!["call-1".to_owned()]
            }
        );
        let note = note_for_bot(&outcome, &resumed);
        assert!(
            note.contains("call-1") && note.contains("do not send them again"),
            "{note}"
        );
    }

    #[test]
    fn the_resumed_pause_resumes_nothing_twice() {
        let w = world();
        let page = linked_tab(&w, &w.thread_a);
        w.service.take_control(page).unwrap();
        open(&w, &w.thread_a, page, "pause-1").unwrap();
        w.service.hand_back(page).unwrap();
        bot_read(&w.service, &w.bots, &w.thread_a, UnixSecs::new(12)).unwrap();
        person_acts(
            &w.service,
            &w.bots,
            &w.thread_a,
            PersonRequest::Resume,
            UnixSecs::new(13),
        )
        .unwrap();
        let (_, again) = person_acts(
            &w.service,
            &w.bots,
            &w.thread_a,
            PersonRequest::Resume,
            UnixSecs::new(14),
        )
        .unwrap();
        assert_eq!(
            again,
            Resumption::AlreadyResumed,
            "a second resume sends nothing again"
        );
    }

    #[test]
    fn a_closed_tab_is_found_when_read_and_the_person_links_a_new_tab_to_resume() {
        let w = world();
        let page = linked_tab(&w, &w.thread_a);
        w.service.take_control(page).unwrap();
        open(&w, &w.thread_a, page, "pause-1").unwrap();
        w.service.hand_back(page).unwrap();
        w.service.remove_test_page(page);

        let state = read_state(&w.service, &w.bots, &w.thread_a, UnixSecs::new(20))
            .unwrap()
            .unwrap();
        assert_eq!(state.stage, Stage::TabClosed);
        assert!(failed_text(navigate(&w, &w.thread_a, "call-3")).contains("no browser tab"));
        assert_eq!(
            person_acts(
                &w.service,
                &w.bots,
                &w.thread_a,
                PersonRequest::Resume,
                UnixSecs::new(21)
            ),
            Err(RouteError::Pause(PauseError::TabGone))
        );

        let other = w.service.put_test_page(bot("ada"), "https://example.org/");
        w.service.assign_agent_page(other).unwrap();
        let (rebound, outcome) = person_acts(
            &w.service,
            &w.bots,
            &w.thread_a,
            PersonRequest::LinkNewTab { page: other },
            UnixSecs::new(22),
        )
        .unwrap();
        assert_eq!(outcome, Resumption::Rebound);
        assert_eq!(rebound.page, other);
        assert_eq!(
            rebound.session,
            w.service.engine_run(),
            "the run is the service's own"
        );
        assert_eq!(tab_for_thread(&w.service, &w.thread_a), Some(other));
    }

    #[test]
    fn a_new_tab_bound_to_another_thread_is_refused_and_the_pause_does_not_move() {
        let w = world();
        let page = linked_tab(&w, &w.thread_a);
        w.service.take_control(page).unwrap();
        open(&w, &w.thread_a, page, "pause-1").unwrap();
        w.service.hand_back(page).unwrap();
        w.service.remove_test_page(page);
        read_state(&w.service, &w.bots, &w.thread_a, UnixSecs::new(20)).unwrap();

        let taken = w.service.put_test_page(bot("ada"), "https://example.org/");
        w.service.assign_agent_page(taken).unwrap();
        link(&w.service, taken, &w.thread_b).unwrap();
        assert_eq!(
            person_acts(
                &w.service,
                &w.bots,
                &w.thread_a,
                PersonRequest::LinkNewTab { page: taken },
                UnixSecs::new(21),
            ),
            Err(RouteError::LinkedToOtherThread)
        );
        let on_disk = store::read(&w.bots, &w.thread_a).unwrap().unwrap();
        assert_eq!(on_disk.stage, Stage::TabClosed, "nothing was written");
    }

    #[test]
    fn a_restarted_engine_never_takes_a_page_id_from_its_earlier_run() {
        let w = world();
        let page = linked_tab(&w, &w.thread_a);
        w.service.take_control(page).unwrap();
        open(&w, &w.thread_a, page, "pause-1").unwrap();

        let restarted = service(&w.home);
        let same_id = restarted.put_test_page(bot("ada"), "https://example.org/");
        assert_eq!(
            same_id, page,
            "a new run starts its page ids again, so the id alone means nothing"
        );
        assert_ne!(restarted.engine_run(), w.service.engine_run());

        let state = read_state(&restarted, &w.bots, &w.thread_a, UnixSecs::new(30))
            .unwrap()
            .unwrap();
        assert_eq!(state.stage, Stage::Restarted, "the id is of another run");
    }

    #[test]
    fn one_threads_pause_is_never_the_others_and_thread_b_cannot_pause_on_thread_a_tab() {
        let w = world();
        let page = linked_tab(&w, &w.thread_a);
        w.service.take_control(page).unwrap();

        assert_eq!(
            open(&w, &w.thread_b, page, "pause-b"),
            Err(RouteError::NotLinked),
            "thread B cannot pause on thread A's tab"
        );
        open(&w, &w.thread_a, page, "pause-a").unwrap();
        assert!(
            read_state(&w.service, &w.bots, &w.thread_b, UnixSecs::new(11))
                .unwrap()
                .is_none(),
            "thread B has no pause"
        );
    }

    #[test]
    fn a_pause_needs_the_person_holding_the_tab_and_a_tab_of_this_bot() {
        let w = world();
        let page = linked_tab(&w, &w.thread_a);
        assert_eq!(
            open(&w, &w.thread_a, page, "pause-1"),
            Err(RouteError::NotHeldByPerson)
        );

        let worktree = w.service.put_test_page(
            PageOwner::Workspace {
                worktree_path: "/work/a".to_owned(),
            },
            URL,
        );
        w.service.assign_agent_page(worktree).unwrap();
        w.service.take_control(worktree).unwrap();
        assert_eq!(
            open(&w, &w.thread_a, worktree, "pause-2"),
            Err(RouteError::NotThisBotsTab)
        );
    }

    #[test]
    fn two_callers_opening_one_pause_at_the_same_moment_leave_one() {
        let w = world();
        let page = linked_tab(&w, &w.thread_a);
        w.service.take_control(page).unwrap();

        let results: Vec<Checkpoint> = std::thread::scope(|scope| {
            let first = scope.spawn(|| open(&w, &w.thread_a, page, "pause-a").unwrap());
            let second = scope.spawn(|| open(&w, &w.thread_a, page, "pause-b").unwrap());
            vec![first.join().unwrap(), second.join().unwrap()]
        });
        assert_eq!(
            results[0].id, results[1].id,
            "both callers get the one pause"
        );
        assert_eq!(
            store::read(&w.bots, &w.thread_a).unwrap().unwrap().id,
            results[0].id
        );
    }

    #[test]
    fn a_discarded_pause_ends_the_work_for_good() {
        let w = world();
        let page = linked_tab(&w, &w.thread_a);
        w.service.take_control(page).unwrap();
        open(&w, &w.thread_a, page, "pause-1").unwrap();
        w.service.hand_back(page).unwrap();

        let (dropped, outcome) = person_acts(
            &w.service,
            &w.bots,
            &w.thread_a,
            PersonRequest::Discard,
            UnixSecs::new(12),
        )
        .unwrap();
        assert_eq!(outcome, Resumption::Dropped);
        assert_eq!(dropped.stage, Stage::Discarded);
        assert!(failed_text(navigate(&w, &w.thread_a, "call-5")).contains("discarded"));
        assert!(note_for_bot(&outcome, &dropped).contains("Do not continue"));
    }
}
