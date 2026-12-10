//! Owns the browser engine process and what Lynx knows about its pages. The engine starts when a
//! page is first needed and stops with the app; if it goes away on its own, the state says so and
//! the next use starts a new one. Every page has an owner (see `page_owner.rs`). The person sees
//! one page at a time, the shown page; an agent works on the page its owner uses.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

use serde_json::Value;

use lynx_browser_protocol::link::{HostLink, LinkEvent};
use lynx_browser_protocol::message::{FromHost, PageCommand, PageEvent, PageId, ToHost};

use super::agent_pointer::{AgentPointer, Controller, CursorShape, Sweep};
use super::browser_error::BrowserError;
use super::browser_state::{BrowserPageInfo, BrowserState, BrowserStatus, BrowserThumbnail};
use super::demonstration::{Step, press_point, step_of, target_at};
use super::engine_files::{self, EngineStatus};
use super::engine_install_error::EngineInstallError;
use super::engine_installer::{EngineInstallLock, EngineProgress, install};
use super::engine_location::locate;
use super::engine_manifest::manifest_url;
use super::page_control::{Holder, PageControl};
use super::page_log::PageLog;
use super::page_owner::PageOwner;
use super::page_thumbnail;
use super::web_address::normalize;

/// The agent's own page load, while it runs: the ask ends when the guard drops, however the call ends.
pub struct AgentLoading<'a> {
    service: &'a BrowserService,
    page: PageId,
}

impl Drop for AgentLoading<'_> {
    fn drop(&mut self) {
        self.service
            .with_control(self.page, PageControl::agent_load_done);
    }
}

/// How long the page has to say what a click landed on, before the step is kept without it.
const CLICK_TARGET_TIMEOUT: Duration = Duration::from_secs(2);

impl BrowserService {
    /// The person starts recording what they do on the tab they hold.
    pub fn start_recording(&self, page: PageId) -> Result<(), BrowserError> {
        let address = self
            .lock()
            .pages
            .get(&page)
            .map(|entry| entry.content.url.clone())
            .ok_or(BrowserError::NotRunning)?;
        let started = self
            .with_control(page, |control| control.start_recording(address))
            .ok_or(BrowserError::NotRunning)?;
        if started {
            Ok(())
        } else {
            Err(BrowserError::NotHeldByPerson)
        }
    }

    /// Stops the recording: what it kept is the draft to review.
    pub fn stop_recording(&self, page: PageId) -> Result<(), BrowserError> {
        self.with_control(page, PageControl::stop_recording)
            .ok_or(BrowserError::NotRunning)
    }

    /// Drops the recording and the draft, if any.
    pub fn discard_recording(&self, page: PageId) -> Result<(), BrowserError> {
        self.with_control(page, PageControl::discard_recording)
            .ok_or(BrowserError::NotRunning)
    }

    /// The person shares the page with the agent: it may read the page again.
    pub fn share_page(&self, page: PageId) -> Result<(), BrowserError> {
        self.with_control(page, PageControl::share)
            .ok_or(BrowserError::NotRunning)
    }

    /// Whether the agent may read this tab now. False once the person typed, navigated or took it,
    /// until the agent navigates to a page of its own or the person shares the page.
    pub fn agent_may_read(&self, page: PageId) -> bool {
        !self.hides_values(page)
    }

    /// The run of this service: the identity a pause keeps for the page ids it holds.
    pub fn engine_run(&self) -> String {
        self.run.clone()
    }

    /// The tab the agents of an owner use, if there is one.
    pub fn agent_page_of(&self, owner: &PageOwner) -> Option<PageId> {
        self.lock().agent_pages.get(owner).copied()
    }

    /// The tabs of an owner linked to a thread, oldest first.
    pub fn linked_pages(&self, owner: &PageOwner, thread: &str) -> Vec<PageId> {
        let inner = self.lock();
        let mut pages: Vec<PageId> = inner
            .pages
            .iter()
            .filter(|(_, entry)| &entry.owner == owner && entry.thread.as_deref() == Some(thread))
            .map(|(id, _)| *id)
            .collect();
        pages.sort_unstable();
        pages
    }

    /// The tabs of an owner that no thread has linked yet, oldest first.
    pub fn unlinked_pages(&self, owner: &PageOwner) -> Vec<PageId> {
        let inner = self.lock();
        let mut pages: Vec<PageId> = inner
            .pages
            .iter()
            .filter(|(_, entry)| &entry.owner == owner && entry.thread.is_none())
            .map(|(id, _)| *id)
            .collect();
        pages.sort_unstable();
        pages
    }

    /// Whether a call is running on the tab right now: it holds the tab's turn.
    pub fn tab_is_busy(&self, page: PageId) -> bool {
        self.turn_of(page)
            .is_some_and(|turn| turn.try_lock().is_err())
    }

    /// The thread a tab is linked to, if one has used it.
    pub fn thread_of(&self, page: PageId) -> Option<String> {
        self.lock()
            .pages
            .get(&page)
            .and_then(|entry| entry.thread.clone())
    }

    /// Links a tab to a thread the first time it is used. Linking again to the same thread changes nothing;
    /// a tab linked to another thread is refused.
    pub fn bind_thread(&self, page: PageId, thread: &str) -> Result<(), BrowserError> {
        let mut inner = self.lock();
        let entry = inner.pages.get_mut(&page).ok_or(BrowserError::NotRunning)?;
        match entry.thread.as_deref() {
            None => {
                entry.thread = Some(thread.to_owned());
                Ok(())
            }
            Some(linked) if linked == thread => Ok(()),
            Some(_) => Err(BrowserError::TabBoundToOtherThread),
        }
    }

    /// The owner of a tab. A skill kept from its script goes to a bot, so the owner says where it can go.
    pub fn owner_of(&self, page: PageId) -> Option<PageOwner> {
        self.lock()
            .pages
            .get(&page)
            .map(|entry| entry.owner.clone())
    }

    /// Whether the person is recording on this tab.
    pub fn is_recording(&self, page: PageId) -> bool {
        self.with_control(page, |control| control.is_recording())
            .unwrap_or(false)
    }

    /// The draft of the last recording stopped on this tab, as the Markdown the person reviews.
    pub fn draft_markdown(&self, page: PageId) -> Option<String> {
        self.with_control(page, |control| {
            control.draft().map(|draft| draft.to_markdown())
        })
        .flatten()
    }
}

/// A name for one run of the service: the start time and a counter, never a process id.
fn new_run_id() -> String {
    static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!(
        "{nanos:x}-{:x}",
        RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}

/// How long a freshly started engine has to say it is ready.
const READY_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a new page has to exist.
const PAGE_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a page has to answer the domains the page log reads, when it is first made.
const DIAGNOSTICS_TIMEOUT: Duration = Duration::from_secs(2);
/// The shortest time between two pictures of one page in the list.
const THUMBNAIL_INTERVAL: Duration = Duration::from_secs(1);

/// The DevTools domains the page log reads, turned on for every page.
const DIAGNOSTIC_DOMAINS: [&str; 4] = [
    "Page.enable",
    "Runtime.enable",
    "Log.enable",
    "Network.enable",
];

/// One frame of a page, BGRA, in device pixels.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Where Lynx tells the interface about changes.
pub trait BrowserEvents: Send + Sync + 'static {
    /// The state of the page the person sees.
    fn state_changed(&self, state: &BrowserState);

    /// The list of pages, for every owner, changed.
    fn pages_changed(&self, _pages: &[BrowserPageInfo]) {}

    /// A page has a new picture for the list.
    fn thumbnail_changed(&self, _page: PageId, _png: &str) {}

    /// No agent is in control of a page any more.
    fn agent_released(&self) {}

    /// Who may act on a page changed: the person took it, or gave it back.
    fn control_changed(&self, _page: PageId, _holder: Holder) {}
}

/// Where frames go to be shown. Called on the link's thread, so it must not block.
pub trait FrameSink: Send + Sync + 'static {
    /// A frame of `page`: the shown page, or a page in its own window.
    fn frame(&self, page: PageId, frame: Frame);

    /// An agent's pointer or control changed, so the view must repaint and keep animating.
    fn pointer_changed(&self) {}
}

#[derive(Clone, Copy)]
struct View {
    width: u32,
    height: u32,
    scale: f32,
}

/// One page of the engine, as Lynx knows it.
struct Page {
    owner: PageOwner,
    /// The engine has said the page exists; commands sent before that would be lost.
    created: bool,
    /// What the page shows: its address, title, loading and history.
    content: BrowserState,
    /// Counts the page loads that began, so a caller can tell its navigation from an earlier one.
    loads_started: u32,
    log: Arc<PageLog>,
    /// The pointer and the mark of an agent in control, drawn over the page by the view.
    pointer: Arc<AgentPointer>,
    /// One agent tool call at a time on this page: two agents must not interleave their clicks.
    turn: Arc<Mutex<()>>,
    /// A thread is waiting for the agent's control of this page to end.
    watching: Arc<AtomicBool>,
    /// The tab is in its own window, not in the main view.
    detached: bool,
    /// The size the person's area of this page has, once a view has given one.
    view: Option<View>,
    /// Who may act on the page: the agent, or the person who took it over.
    control: PageControl,
    /// The harness of the agent in control of the page, while it is.
    agent: Option<String>,
    /// The last picture of the page, as base64 PNG, and when it was made.
    thumbnail: Option<String>,
    thumbnail_at: Option<Instant>,
    /// The bot thread the tab is linked to, once that thread has used it. A tab belongs to one thread.
    thread: Option<String>,
}

impl Page {
    fn new(owner: PageOwner) -> Self {
        Self {
            owner,
            created: false,
            content: BrowserState::default(),
            loads_started: 0,
            log: Arc::new(PageLog::default()),
            pointer: Arc::new(AgentPointer::default()),
            turn: Arc::new(Mutex::new(())),
            watching: Arc::new(AtomicBool::new(false)),
            control: PageControl::default(),
            agent: None,
            thumbnail: None,
            thumbnail_at: None,
            thread: None,
            detached: false,
            view: None,
        }
    }

    fn info(&self, id: PageId, agent_page: bool) -> BrowserPageInfo {
        BrowserPageInfo {
            id,
            owner: self.owner.clone(),
            url: self.content.url.clone(),
            title: self.content.title.clone(),
            loading: self.content.loading,
            agent: self.agent.clone(),
            detached: self.detached,
            agent_page,
            holder: self.control.holder(),
        }
    }
}

struct Inner {
    link: Option<Arc<HostLink>>,
    /// The engine's own status and the error it failed with, if any.
    engine: BrowserStatus,
    engine_error: Option<String>,
    pages: HashMap<PageId, Page>,
    /// The page each owner's agents use.
    agent_pages: HashMap<PageOwner, PageId>,
    /// The page the person sees.
    shown: Option<PageId>,
    next_page: PageId,
    /// The size of the area the person sees; every page is given it.
    view: Option<View>,
    /// Whether the person sees the browser now; only the shown page is ever drawn.
    visible: bool,
    /// The state the interface was last told about for each page, so an unchanged one is not sent again.
    published: HashMap<Option<PageId>, BrowserState>,
    /// The page list the interface was last told about, for the same reason.
    published_pages: Vec<BrowserPageInfo>,
}

impl Inner {
    /// The state of the engine, and of `page`'s content when there is one.
    fn describe(&self, page: Option<PageId>) -> BrowserState {
        let content = page
            .and_then(|page| self.pages.get(&page))
            .map(|page| page.content.clone())
            .unwrap_or_default();
        BrowserState {
            status: self.engine,
            url: content.url,
            title: content.title,
            loading: content.loading,
            can_go_back: content.can_go_back,
            can_go_forward: content.can_go_forward,
            error: self.engine_error.clone().or(content.error),
            detached: page
                .is_some_and(|id| self.pages.get(&id).is_some_and(|entry| entry.detached)),
            page,
        }
    }

    fn page_list(&self) -> Vec<BrowserPageInfo> {
        let mut ids: Vec<PageId> = self.pages.keys().copied().collect();
        ids.sort_unstable();
        ids.iter()
            .filter_map(|id| {
                let page = self.pages.get(id)?;
                Some(page.info(*id, self.agent_pages.get(&page.owner) == Some(id)))
            })
            .collect()
    }
}

/// What the page answered to a DevTools call: its result, or the message of its error.
type CdpAnswer = Result<Value, String>;

pub struct BrowserService {
    lynx_home: PathBuf,
    events: Arc<dyn BrowserEvents>,
    frames: Arc<dyn FrameSink>,
    inner: Mutex<Inner>,
    /// Starting the engine takes a while and the lock is released meanwhile; this keeps two
    /// callers from starting two engines.
    starting: Mutex<()>,
    state_changed: Condvar,
    /// Set while the engine is being stopped on purpose, so its closing is not reported as a crash.
    stopping: AtomicBool,
    /// DevTools calls waiting for their answer, by the id they went out with.
    cdp_waiting: Mutex<HashMap<u32, Sender<CdpAnswer>>>,
    next_cdp_id: AtomicU32,
    /// One engine install at a time.
    installing: EngineInstallLock,
    /// Names this run of the service. A new run, after the app starts again, never shares a page id
    /// with an earlier one, so a page id kept from before is not mistaken for a tab of this run.
    run: String,
}

impl BrowserService {
    pub fn new(
        lynx_home: PathBuf,
        events: Arc<dyn BrowserEvents>,
        frames: Arc<dyn FrameSink>,
    ) -> Self {
        Self {
            lynx_home,
            events,
            frames,
            inner: Mutex::new(Inner {
                link: None,
                engine: BrowserStatus::Stopped,
                engine_error: None,
                pages: HashMap::new(),
                agent_pages: HashMap::new(),
                shown: None,
                next_page: 1,
                view: None,
                visible: true,
                published: HashMap::new(),
                published_pages: Vec::new(),
            }),
            starting: Mutex::new(()),
            state_changed: Condvar::new(),
            stopping: AtomicBool::new(false),
            cdp_waiting: Mutex::new(HashMap::new()),
            next_cdp_id: AtomicU32::new(1),
            installing: EngineInstallLock::default(),
            run: new_run_id(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn cdp_waiting(&self) -> MutexGuard<'_, HashMap<u32, Sender<CdpAnswer>>> {
        self.cdp_waiting
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// What engine is installed, and whether this app can run it.
    pub fn engine_status(&self) -> EngineStatus {
        engine_files::read_status(&self.lynx_home)
    }

    /// Downloads the engine and puts it in place. Blocks until it is done, so call it off the
    /// async runtime. The running engine, if any, is stopped first: its files are about to change.
    pub fn install_engine(
        &self,
        force: bool,
        report: &mut dyn FnMut(EngineProgress),
    ) -> Result<EngineStatus, BrowserError> {
        let _only_one = self.installing.acquire().ok_or(EngineInstallError::Busy)?;
        if cfg!(windows) {
            // Windows will not replace a folder with a running program in it.
            self.shutdown();
        }
        install(&self.lynx_home, &manifest_url(), force, report)?;
        // An engine that failed to start, or was missing, is not a failure any more.
        let mut inner = self.lock();
        if inner.link.is_none() {
            inner.engine = BrowserStatus::Stopped;
            inner.engine_error = None;
            self.publish(&mut inner);
        }
        drop(inner);
        Ok(self.engine_status())
    }

    /// Stops the engine and deletes what the installer put on disk.
    pub fn remove_engine(&self) -> Result<EngineStatus, BrowserError> {
        let _only_one = self.installing.acquire().ok_or(EngineInstallError::Busy)?;
        self.shutdown();
        engine_files::remove(&self.lynx_home)
            .map_err(|error| EngineInstallError::io(&self.lynx_home.join("engine"), error))?;
        Ok(self.engine_status())
    }

    /// The state the interface shows: the shown page on top of the engine's status.
    pub fn state(&self) -> BrowserState {
        let inner = self.lock();
        inner.describe(inner.shown)
    }

    /// The state of one page, for the agent working on it.
    pub fn state_of(&self, page: PageId) -> BrowserState {
        self.lock().describe(Some(page))
    }

    /// Every page, for every owner, in the order they were made.
    pub fn pages(&self) -> Vec<BrowserPageInfo> {
        self.lock().page_list()
    }

    /// The last picture of every page that has one.
    pub fn thumbnails(&self) -> Vec<BrowserThumbnail> {
        let inner = self.lock();
        let mut thumbnails: Vec<BrowserThumbnail> = inner
            .pages
            .iter()
            .filter_map(|(id, page)| {
                page.thumbnail.as_ref().map(|png| BrowserThumbnail {
                    page: *id,
                    png: png.clone(),
                })
            })
            .collect();
        thumbnails.sort_by_key(|thumbnail| thumbnail.page);
        thumbnails
    }

    /// Whether `page` is the one the person sees.
    pub fn is_shown(&self, page: PageId) -> bool {
        self.lock().shown == Some(page)
    }

    /// Tells the interface when what it shows has changed, and only then.
    fn publish(&self, inner: &mut Inner) {
        // The shown page and every page in its own window each have a state of their own.
        let mut described = vec![inner.shown];
        described.extend(
            inner
                .pages
                .iter()
                .filter(|(_, entry)| entry.detached)
                .map(|(id, _)| Some(*id)),
        );
        for key in described {
            let state = inner.describe(key);
            if inner.published.get(&key) != Some(&state) {
                inner.published.insert(key, state.clone());
                self.events.state_changed(&state);
            }
        }
        let pages = inner.page_list();
        if pages != inner.published_pages {
            inner.published_pages = pages.clone();
            self.events.pages_changed(&pages);
        }
        self.state_changed.notify_all();
    }

    fn fail_engine(&self, inner: &mut Inner, message: String) {
        inner.engine = BrowserStatus::Failed;
        inner.engine_error = Some(message);
        self.publish(inner);
    }

    /// Starts the engine if it is not running, and waits until it is ready. Blocks for the
    /// engine's start-up, so call it off the async runtime.
    pub fn ensure_running(self: &Arc<Self>) -> Result<(), BrowserError> {
        let _one_at_a_time = self
            .starting
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut inner = self.lock();
        if inner.link.as_ref().is_some_and(|link| link.is_alive()) {
            return Ok(());
        }
        let host = locate(&self.lynx_home)
            .inspect_err(|error| self.fail_engine(&mut inner, error.to_string()))?;

        self.stopping.store(false, Ordering::Release);
        inner.engine = BrowserStatus::Starting;
        inner.engine_error = None;
        self.publish(&mut inner);

        // The callback runs before `spawn` has returned the link, so it reaches it through a cell
        // filled in right after. Frames only start once a page exists.
        let cell: Arc<OnceLock<Weak<HostLink>>> = Arc::new(OnceLock::new());
        let service = Arc::downgrade(self);
        let callback_cell = Arc::clone(&cell);
        // Starting the host takes a moment; do not hold the lock while it connects.
        drop(inner);
        let link = HostLink::spawn(&host, move |event| {
            if let Some(service) = service.upgrade() {
                service.on_link_event(event, callback_cell.get());
            }
        });
        let mut inner = self.lock();
        let link = match link {
            Ok(link) => Arc::new(link),
            Err(error) => {
                let error = BrowserError::from(error);
                self.fail_engine(&mut inner, error.to_string());
                return Err(error);
            }
        };
        let _ = cell.set(Arc::downgrade(&link));
        inner.link = Some(Arc::clone(&link));

        // The engine takes commands once it says it is ready.
        let (mut inner, timeout) = self
            .state_changed
            .wait_timeout_while(inner, READY_TIMEOUT, |inner| {
                inner.engine == BrowserStatus::Starting
            })
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if inner.engine != BrowserStatus::Running {
            let message = if timeout.timed_out() {
                "the browser engine did not become ready".to_owned()
            } else {
                inner
                    .engine_error
                    .clone()
                    .unwrap_or_else(|| "the browser engine stopped".to_owned())
            };
            inner.link = None;
            self.fail_engine(&mut inner, message.clone());
            return Err(BrowserError::EngineFailed(message));
        }
        Ok(())
    }

    /// The page an owner's agents use, made the first time an agent needs one. Blocks until the
    /// engine has made it, so call it off the async runtime.
    pub fn page_for(self: &Arc<Self>, owner: &PageOwner) -> Result<PageId, BrowserError> {
        self.ensure_running()?;
        self.make_page(owner.clone(), true)
    }

    /// A new page for an owner, shown to the person and navigated to `url` when given. Blocks
    /// until the engine has made it, so call it off the async runtime.
    pub fn new_page(
        self: &Arc<Self>,
        owner: PageOwner,
        url: Option<&str>,
    ) -> Result<BrowserPageInfo, BrowserError> {
        let address = url.map(normalize).transpose()?;
        self.ensure_running()?;
        let page = self.make_page(owner, false)?;
        self.show_page(page)?;
        if let Some(address) = address {
            self.send(page, PageCommand::Navigate { url: address })?;
        }
        self.page_info(page).ok_or(BrowserError::NotRunning)
    }

    /// Prepare a page without changing the visible page. A remote preview
    /// request can finish after the user has switched hosts or workbenches.
    pub fn new_background_page(
        self: &Arc<Self>,
        owner: PageOwner,
        url: &str,
    ) -> Result<BrowserPageInfo, BrowserError> {
        let address = normalize(url)?;
        self.ensure_running()?;
        let page = self.make_page(owner, false)?;
        if let Err(error) = self.send(page, PageCommand::Navigate { url: address }) {
            let _ = self.close_page(page);
            return Err(error);
        }
        self.page_info(page).ok_or(BrowserError::NotRunning)
    }

    /// The registry's view of one page.
    pub fn page_info(&self, page: PageId) -> Option<BrowserPageInfo> {
        self.lock()
            .page_list()
            .into_iter()
            .find(|info| info.id == page)
    }

    /// Makes `page` the tab its owner's agents use. The tab they used before stays open as an
    /// ordinary one.
    pub fn assign_agent_page(&self, page: PageId) -> Result<(), BrowserError> {
        let mut inner = self.lock();
        let Some(owner) = inner
            .pages
            .get(&page)
            .filter(|entry| entry.created)
            .map(|entry| entry.owner.clone())
        else {
            return Err(BrowserError::NotRunning);
        };
        // A tab the person holds keeps its agent until they give it back: the agent could not act
        // on it, and the person could not give it back from a tab that is no longer the agent's.
        if let Some(current) = inner.agent_pages.get(&owner).copied()
            && inner
                .pages
                .get(&current)
                .is_some_and(|entry| entry.control.holder() == Holder::Person)
        {
            return Err(BrowserError::HeldByPerson);
        }
        inner.agent_pages.insert(owner, page);
        self.publish(&mut inner);
        Ok(())
    }

    /// Makes a page for `owner`, or returns the owner's agent page when `agent` is set and it
    /// exists. The engine must be running.
    fn make_page(self: &Arc<Self>, owner: PageOwner, agent: bool) -> Result<PageId, BrowserError> {
        let page = {
            let mut inner = self.lock();
            if agent && let Some(existing) = inner.agent_pages.get(&owner).copied() {
                drop(inner);
                self.wait_created(existing)?;
                return Ok(existing);
            }
            let page = inner.next_page;
            inner.next_page += 1;
            inner.pages.insert(page, Page::new(owner.clone()));
            if agent {
                inner.agent_pages.insert(owner, page);
            }
            page
        };
        let link = self.lock().link.clone().ok_or(BrowserError::NotRunning)?;
        if let Err(error) = link.send(&ToHost::CreatePage { page }) {
            self.forget_page(page);
            return Err(error.into());
        }
        if let Err(error) = self.wait_created(page) {
            self.forget_page(page);
            return Err(error);
        }
        // A request sent before the page log's domains are on is never seen, so they are awaited
        // here. A refused or unanswered call is not an error: a later attach turns them on again.
        for method in DIAGNOSTIC_DOMAINS {
            let _ = self.cdp(page, method, Value::Null, DIAGNOSTICS_TIMEOUT);
        }
        Ok(page)
    }

    /// Waits until the engine has made `page`.
    fn wait_created(&self, page: PageId) -> Result<(), BrowserError> {
        let inner = self.lock();
        let (inner, timeout) = self
            .state_changed
            .wait_timeout_while(inner, PAGE_TIMEOUT, |inner| {
                inner.pages.get(&page).is_some_and(|entry| !entry.created)
            })
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if inner.pages.get(&page).is_some_and(|entry| entry.created) {
            return Ok(());
        }
        let message = if timeout.timed_out() {
            "the browser engine did not make the page"
        } else {
            "the browser engine stopped"
        };
        Err(BrowserError::EngineFailed(message.to_owned()))
    }

    /// Drops a page Lynx has not got from the engine, so the owner can ask for a new one.
    fn forget_page(&self, page: PageId) {
        let mut inner = self.lock();
        inner.pages.remove(&page);
        inner.agent_pages.retain(|_, owned| *owned != page);
        if inner.shown == Some(page) {
            inner.shown = None;
        }
    }

    /// Shows `page` to the person, and hides the page that was shown before.
    pub fn show_page(&self, page: PageId) -> Result<BrowserState, BrowserError> {
        let previous = {
            let mut inner = self.lock();
            if !inner.pages.get(&page).is_some_and(|entry| entry.created) {
                return Err(BrowserError::NotRunning);
            }
            // A tab in its own window can be the shown one: the main view says where it is instead
            // of drawing it, and the window is brought forward by the caller.
            inner.shown.replace(page)
        };
        if let Some(previous) = previous.filter(|previous| *previous != page) {
            self.apply_visibility(previous);
        }
        self.apply_visibility(page);
        let mut inner = self.lock();
        self.publish(&mut inner);
        Ok(inner.describe(Some(page)))
    }

    /// Moves a page into its own window. If it was the shown page it stays selected in the main
    /// view, which says the tab is in a window until the window closes.
    pub fn detach_page(&self, page: PageId) -> Result<(), BrowserError> {
        {
            let mut inner = self.lock();
            if !inner.pages.get(&page).is_some_and(|entry| entry.created) {
                return Err(BrowserError::NotRunning);
            }
            if let Some(entry) = inner.pages.get_mut(&page) {
                entry.detached = true;
            }
            self.publish(&mut inner);
        }
        self.apply_visibility(page);
        Ok(())
    }

    /// Brings a page back from its own window into the main view, where it is shown.
    pub fn attach_page(&self, page: PageId) -> Result<BrowserState, BrowserError> {
        let previous = {
            let mut inner = self.lock();
            let Some(entry) = inner.pages.get_mut(&page) else {
                return Err(BrowserError::NotRunning);
            };
            if !entry.detached {
                return Ok(inner.describe(Some(page)));
            }
            entry.detached = false;
            let previous = inner.shown.replace(page);
            self.publish(&mut inner);
            previous
        };
        if let Some(previous) = previous.filter(|previous| *previous != page) {
            self.apply_visibility(previous);
        }
        self.apply_visibility(page);
        Ok(self.state())
    }

    /// Whether a page is in its own window.
    pub fn is_detached(&self, page: PageId) -> bool {
        self.lock()
            .pages
            .get(&page)
            .is_some_and(|entry| entry.detached)
    }

    /// Tells the engine whether a page is painted: the shown page while the person sees the browser,
    /// and any page in its own window.
    fn apply_visibility(&self, page: PageId) {
        let (link, visible) = {
            let inner = self.lock();
            if !inner.pages.get(&page).is_some_and(|entry| entry.created) {
                return;
            }
            (inner.link.clone(), wants_visible(&inner, page))
        };
        if let Some(link) = link {
            let _ = link.send(&ToHost::Page {
                page,
                command: PageCommand::Visible { visible },
            });
        }
    }

    /// Closes a page. Nothing is shown afterwards if it was the shown one. A page that does not
    /// exist is already closed.
    pub fn close_page(&self, page: PageId) -> Result<(), BrowserError> {
        let link = {
            let mut inner = self.lock();
            if !inner.pages.contains_key(&page) {
                return Ok(());
            }
            let link = inner.link.clone().ok_or(BrowserError::NotRunning)?;
            if inner.shown == Some(page) {
                inner.shown = None;
            }
            inner.pages.remove(&page);
            inner.agent_pages.retain(|_, owned| *owned != page);
            self.publish(&mut inner);
            link
        };
        link.send(&ToHost::ClosePage { page })
            .map_err(BrowserError::from)
    }

    /// Starts the engine if needed. When an address is given and a page is shown, that page goes
    /// to it. Blocks for the engine's start-up, so call it off the async runtime.
    pub fn open(self: &Arc<Self>, url: Option<&str>) -> Result<BrowserState, BrowserError> {
        let address = url.map(normalize).transpose()?;
        self.ensure_running()?;
        let shown = self.lock().shown;
        if let (Some(address), Some(page)) = (address, shown) {
            self.send(page, PageCommand::Navigate { url: address })?;
        }
        Ok(self.state())
    }

    /// Goes to what was typed in the address bar of the shown page.
    pub fn navigate(&self, input: &str) -> Result<(), BrowserError> {
        let url = normalize(input)?;
        self.send_shown(PageCommand::Navigate { url })
    }

    /// Sends one command to the shown page.
    pub fn send_shown(&self, command: PageCommand) -> Result<(), BrowserError> {
        let page = self.lock().shown.ok_or(BrowserError::NotRunning)?;
        // The person's own navigation, from the address or the toolbar. Only the person sends these:
        // the agent sends to its own page. What they entered may show in the page's address.
        self.with_control(page, PageControl::typed_by_person);
        self.send(page, command)
    }

    /// Sends one command to a page, if the engine is running.
    pub fn send(&self, page: PageId, command: PageCommand) -> Result<(), BrowserError> {
        self.send_link(&ToHost::Page { page, command })
    }

    fn send_link(&self, message: &ToHost) -> Result<(), BrowserError> {
        let link = self.lock().link.clone().ok_or(BrowserError::NotRunning)?;
        link.send(message).map_err(BrowserError::from)
    }

    /// The DevTools domains the page log reads, on for one page.
    fn diagnostic_calls(&self, page: PageId) -> Vec<ToHost> {
        DIAGNOSTIC_DOMAINS
            .iter()
            .map(|method| ToHost::Page {
                page,
                command: PageCommand::Cdp {
                    id: self.next_cdp_id.fetch_add(1, Ordering::Relaxed),
                    method: (*method).to_owned(),
                    params: Value::Null,
                },
            })
            .collect()
    }

    /// Turns on the diagnostics of one page. Calls that need no answer, so it is safe to make
    /// from the link's own thread.
    fn enable_diagnostics(&self, page: PageId) {
        for call in self.diagnostic_calls(page) {
            let _ = self.send_link(&call);
        }
    }

    /// The page's log of console and requests.
    pub fn log_of(&self, page: PageId) -> Arc<PageLog> {
        self.lock().pages.get(&page).map_or_else(
            || Arc::new(PageLog::default()),
            |entry| Arc::clone(&entry.log),
        )
    }

    /// The gate that keeps one agent tool call at a time on a page.
    pub fn turn_of(&self, page: PageId) -> Option<Arc<Mutex<()>>> {
        self.lock()
            .pages
            .get(&page)
            .map(|entry| Arc::clone(&entry.turn))
    }

    fn with_control<T>(
        &self,
        page: PageId,
        change: impl FnOnce(&mut PageControl) -> T,
    ) -> Option<T> {
        self.lock()
            .pages
            .get_mut(&page)
            .map(|entry| change(&mut entry.control))
    }

    /// Who may act on the page now.
    pub fn holder_of(&self, page: PageId) -> Holder {
        self.with_control(page, |control| control.holder())
            .unwrap_or_default()
    }

    /// Whether the agent must read the page again before its next call, because the person gave
    /// the page back. Answers true once.
    pub fn take_returned(&self, page: PageId) -> bool {
        self.with_control(page, PageControl::take_returned)
            .unwrap_or(false)
    }

    /// Whether field values must be left out of what the agent reads: the person typed in the
    /// page since it last loaded.
    pub fn hides_values(&self, page: PageId) -> bool {
        self.with_control(page, |control| control.hides_values())
            .unwrap_or(false)
    }

    /// A command the person made on a page through its view. What they type, edit or navigate to keeps
    /// the page from the agent until it navigates or the person shares it. While they record, what they
    /// do is kept as a step, and a click is asked of the page what it landed on.
    pub fn person_input(
        self: &Arc<Self>,
        page: PageId,
        command: PageCommand,
    ) -> Result<(), BrowserError> {
        let step = step_of(&command);
        // Keys, text and edits can change what a field holds; a click or a scroll cannot.
        let changes_text = matches!(step, Some(Step::Typing | Step::Key(_) | Step::Edit(_)));
        let kept = self
            .with_control(page, |control| {
                if changes_text {
                    control.typed_by_person();
                }
                step.and_then(|step| control.record(step))
            })
            .flatten();
        if let (Some(at), Some(point)) = (kept, press_point(&command)) {
            self.resolve_target(page, at, point);
        }
        self.send(page, command)
    }

    /// Asks the page what the person's click landed on, on a thread of its own: their input arrives on
    /// the thread that must not wait for the engine. The answer fills the step only of its own hold.
    fn resolve_target(self: &Arc<Self>, page: PageId, at: (u64, usize), point: (i32, i32)) {
        let service = Arc::clone(self);
        let _ = std::thread::Builder::new()
            .name("browser-click-target".to_owned())
            .spawn(move || {
                let target = target_at(point, |method, params| {
                    service.cdp(page, method, params, CLICK_TARGET_TIMEOUT)
                });
                if let Some(target) = target {
                    service.with_control(page, |control| control.set_target(at, target));
                }
            });
    }

    /// The agent asks for a load of the page. While the guard lives, the load that begins is the
    /// agent's own, and only it clears what the person typed.
    pub fn agent_loading(&self, page: PageId) -> AgentLoading<'_> {
        self.with_control(page, PageControl::expect_agent_load);
        AgentLoading {
            service: self,
            page,
        }
    }

    /// The person takes the agent's tab. From now on the agent is refused; the call waits for the
    /// tool call the agent is in the middle of on the page, if any, so the two never act at once.
    pub fn take_control(&self, page: PageId) -> Result<(), BrowserError> {
        let (taken, turn, pointer) = {
            let mut inner = self.lock();
            let owner = inner
                .pages
                .get(&page)
                .filter(|entry| entry.created)
                .map(|entry| entry.owner.clone())
                .ok_or(BrowserError::NotRunning)?;
            if inner.agent_pages.get(&owner) != Some(&page) {
                return Err(BrowserError::NotAgentTab);
            }
            let entry = inner.pages.get_mut(&page).ok_or(BrowserError::NotRunning)?;
            let taken = entry.control.take();
            (taken, Arc::clone(&entry.turn), Arc::clone(&entry.pointer))
        };
        if !taken {
            return Ok(());
        }
        // The interface learns at once that the person holds the tab, before the wait below.
        self.events.control_changed(page, Holder::Person);
        // The agent's mark leaves at once, and the person sees the tab.
        pointer.release();
        self.clear_agent(page);
        self.events.agent_released();
        self.show_page(page)?;
        drop(turn.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
        Ok(())
    }

    /// The person gives the agent's tab back. The agent's next call starts by reading the page as
    /// it is now.
    pub fn hand_back(&self, page: PageId) -> Result<(), BrowserError> {
        let given = self
            .with_control(page, PageControl::give_back)
            .ok_or(BrowserError::NotRunning)?;
        if given {
            // What the page said while the person held it is not shown to the agent.
            self.log_of(page).clear();
            self.events.control_changed(page, Holder::Agent);
        }
        Ok(())
    }

    /// Takes a page out of the registry as the engine does when it closes the tab, for the tests of its callers.
    #[cfg(test)]
    pub(crate) fn remove_test_page(&self, page: PageId) {
        self.lock().pages.remove(&page);
    }

    /// Puts a page in the registry as the engine would have made it, for the tests of its callers.
    #[cfg(test)]
    pub(crate) fn put_test_page(&self, owner: PageOwner, url: &str) -> PageId {
        let mut inner = self.lock();
        let page = inner.next_page;
        inner.next_page += 1;
        let mut entry = Page::new(owner);
        entry.created = true;
        entry.content.url = url.to_owned();
        inner.pages.insert(page, entry);
        page
    }

    pub fn pointer_of(&self, page: PageId) -> Option<Arc<AgentPointer>> {
        self.lock()
            .pages
            .get(&page)
            .map(|entry| Arc::clone(&entry.pointer))
    }

    /// The pointer and the label of an agent that starts a tool on a page.
    pub fn agent_begins(self: &Arc<Self>, page: PageId, who: &Controller, label: &str) {
        let Some(pointer) = self.pointer_of(page) else {
            return;
        };
        let now = Instant::now();
        pointer.begin(who, label, now);
        // Whatever the agent does first, the person should see where it is: the pointer appears
        // in the middle of the page and moves from there.
        if !pointer.is_placed()
            && let Some(view) = self.lock().view
        {
            let middle = (f64::from(view.width) / 2.0, f64::from(view.height) / 2.0);
            pointer.move_to(middle, now);
        }
        {
            let mut inner = self.lock();
            if let Some(entry) = inner.pages.get_mut(&page) {
                entry.agent = Some(who.harness.clone());
            }
            self.publish(&mut inner);
        }
        self.repaint(page);
        self.watch_control(page);
    }

    /// The tool is done: the label stays as it is, and the dots stop.
    pub fn agent_ends(&self, page: PageId) {
        if let Some(pointer) = self.pointer_of(page) {
            pointer.end(Instant::now());
        }
        self.repaint(page);
    }

    /// Moves the agent's pointer to a point of the page, and waits until it gets there.
    pub fn agent_moves_to(&self, page: PageId, to: (f64, f64)) {
        let Some(pointer) = self.pointer_of(page) else {
            return;
        };
        let travel = pointer.move_to(to, Instant::now());
        self.repaint(page);
        std::thread::sleep(travel);
    }

    /// The pointer drifts while the agent reads or scrolls; the tool does not wait for it.
    pub fn agent_sweeps(&self, page: PageId, sweep: Sweep) {
        if let Some(pointer) = self.pointer_of(page) {
            pointer.sweep(sweep, Instant::now());
        }
        self.repaint(page);
    }

    /// The pointer becomes the arrow, or the text cursor over a field.
    pub fn agent_cursor(&self, page: PageId, cursor: CursorShape) {
        if let Some(pointer) = self.pointer_of(page) {
            pointer.set_cursor(cursor);
        }
        self.repaint(page);
    }

    /// The agent's pointer presses.
    pub fn agent_clicks(&self, page: PageId) {
        if let Some(pointer) = self.pointer_of(page) {
            pointer.click(Instant::now());
        }
        self.repaint(page);
    }

    /// The view repaints only for the page the person sees.
    fn repaint(&self, page: PageId) {
        if self.is_shown(page) {
            self.frames.pointer_changed();
        }
    }

    /// Forgets the agent in control of a page, once its control is over.
    fn clear_agent(&self, page: PageId) {
        let mut inner = self.lock();
        if let Some(entry) = inner.pages.get_mut(&page) {
            entry.agent = None;
        }
        self.publish(&mut inner);
    }

    /// Tells the interface once control is over. One watcher runs at a time per page, for as long
    /// as an agent is in control of it.
    fn watch_control(self: &Arc<Self>, page: PageId) {
        let Some((pointer, watching)) = self
            .lock()
            .pages
            .get(&page)
            .map(|entry| (Arc::clone(&entry.pointer), Arc::clone(&entry.watching)))
        else {
            return;
        };
        if watching.swap(true, Ordering::AcqRel) {
            return;
        }
        let events = Arc::clone(&self.events);
        let flag = Arc::clone(&watching);
        let service = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("agent-control-watch".to_owned())
            .spawn(move || {
                while pointer.view(Instant::now()).is_some() {
                    std::thread::sleep(Duration::from_millis(200));
                }
                flag.store(false, Ordering::Release);
                if let Some(service) = service.upgrade() {
                    service.clear_agent(page);
                }
                events.agent_released();
            });
        if spawned.is_err() {
            watching.store(false, Ordering::Release);
        }
    }

    /// Runs on the link's reader thread for everything the engine says.
    fn on_link_event(&self, event: LinkEvent, link: Option<&Weak<HostLink>>) {
        match event {
            LinkEvent::Message(FromHost::Ready) => {
                let mut inner = self.lock();
                inner.engine = BrowserStatus::Running;
                self.publish(&mut inner);
            }
            LinkEvent::Message(FromHost::PageCreated { page }) => self.on_page_created(page),
            LinkEvent::Message(FromHost::PageClosed { page }) => {
                let mut inner = self.lock();
                inner.pages.remove(&page);
                inner.agent_pages.retain(|_, owned| *owned != page);
                if inner.shown == Some(page) {
                    inner.shown = None;
                }
                self.publish(&mut inner);
            }
            LinkEvent::Message(FromHost::Page { page, event }) => {
                self.on_page_event(page, event, link);
            }
            LinkEvent::Closed => {
                let stopping = self.stopping.load(Ordering::Acquire);
                let mut inner = self.lock();
                for entry in inner.pages.values() {
                    entry.pointer.release();
                }
                inner.pages.clear();
                inner.agent_pages.clear();
                inner.shown = None;
                inner.link = None;
                inner.engine = if stopping {
                    BrowserStatus::Stopped
                } else {
                    BrowserStatus::Failed
                };
                inner.engine_error = (!stopping).then(|| "the browser engine stopped".to_owned());
                self.cdp_waiting().clear();
                self.publish(&mut inner);
            }
        }
    }

    /// The engine made a page. What was asked for before it existed is sent first, then callers
    /// waiting for it are woken.
    fn on_page_created(&self, page: PageId) {
        let mut inner = self.lock();
        let visible = wants_visible(&inner, page);
        let view = inner
            .pages
            .get(&page)
            .and_then(|entry| entry.view)
            .or(inner.view);
        if let Some(link) = inner.link.clone() {
            let _ = link.send(&ToHost::Page {
                page,
                command: PageCommand::Visible { visible },
            });
            if let Some(view) = view {
                let _ = link.send(&ToHost::Page {
                    page,
                    command: PageCommand::Resize {
                        width: view.width,
                        height: view.height,
                        scale: view.scale,
                    },
                });
            }
        }
        if let Some(entry) = inner.pages.get_mut(&page) {
            entry.created = true;
        }
        self.state_changed.notify_all();
    }

    fn on_page_event(&self, page: PageId, event: PageEvent, link: Option<&Weak<HostLink>>) {
        match event {
            PageEvent::Frame {
                slot,
                width,
                height,
            } => {
                let Some(link) = link.and_then(Weak::upgrade) else {
                    return;
                };
                // A frame is copied only when the person sees it, or when the list needs a picture.
                let (shown, due) = {
                    let inner = self.lock();
                    (
                        inner.shown == Some(page)
                            || inner.pages.get(&page).is_some_and(|entry| entry.detached),
                        inner.pages.get(&page).is_some_and(|entry| {
                            entry
                                .thumbnail_at
                                .is_none_or(|at| at.elapsed() >= THUMBNAIL_INTERVAL)
                        }),
                    )
                };
                if shown || due {
                    let mut pixels = Vec::new();
                    if link.copy_frame(slot, width, height, &mut pixels).is_ok() {
                        if due && let Some(png) = page_thumbnail::encode(width, height, &pixels) {
                            self.store_thumbnail(page, &png);
                        }
                        if shown {
                            self.frames.frame(
                                page,
                                Frame {
                                    width,
                                    height,
                                    pixels,
                                },
                            );
                        }
                    }
                }
                // Copied, so the engine may paint into the slot again.
                let _ = link.send(&ToHost::FrameDone { slot });
            }
            PageEvent::CdpResult { id, ok, result } => {
                let waiting = self.cdp_waiting().remove(&id);
                if let Some(waiting) = waiting {
                    let answer = if ok {
                        Ok(result)
                    } else {
                        Err(error_text(&result))
                    };
                    let _ = waiting.send(answer);
                }
            }
            PageEvent::CdpEvent { method, params } => {
                let log = self.log_of(page);
                log.apply_event(&method, &params);
            }
            PageEvent::Notice { text, .. } => {
                let log = self.log_of(page);
                log.add_notice(&text);
            }
            PageEvent::DevToolsAttached => self.enable_diagnostics(page),
            other => {
                let mut inner = self.lock();
                if let Some(entry) = inner.pages.get_mut(&page) {
                    if matches!(other, PageEvent::Loading { loading: true, .. }) {
                        entry.loads_started = entry.loads_started.wrapping_add(1);
                        entry.control.loaded();
                    }
                    entry.content.apply(&other);
                }
                self.publish(&mut inner);
            }
        }
    }

    /// Keeps the picture of a page for the list, and tells the interface about it.
    fn store_thumbnail(&self, page: PageId, png: &str) {
        {
            let mut inner = self.lock();
            let Some(entry) = inner.pages.get_mut(&page) else {
                return;
            };
            entry.thumbnail = Some(png.to_owned());
            entry.thumbnail_at = Some(Instant::now());
        }
        self.events.thumbnail_changed(page, png);
    }

    /// How many page loads have begun so far. Read it before starting a navigation, then hand it
    /// to [`BrowserService::wait_until_loaded`].
    pub fn loads_started(&self, page: PageId) -> u32 {
        self.lock()
            .pages
            .get(&page)
            .map_or(0, |entry| entry.loads_started)
    }

    /// Waits for the load that began after `loads_before` to finish. A navigation that never
    /// loads anything (a link to the same page, say) is given a moment to start and then ignored.
    pub fn wait_until_loaded(&self, page: PageId, loads_before: u32, timeout: Duration) {
        const GRACE: Duration = Duration::from_millis(600);
        let started = Instant::now();
        let pointer = self.pointer_of(page);
        let mut inner = self.lock();
        while let Some(entry) = inner.pages.get(&page) {
            let begun = entry.loads_started != loads_before;
            let loading = entry.content.loading;
            let elapsed = started.elapsed();
            let settled = if begun { !loading } else { elapsed >= GRACE };
            // While the page loads because of the agent, its label gives way to a ring.
            if let Some(pointer) = &pointer {
                pointer.set_loading(begun && loading);
            }
            if settled || elapsed >= timeout || inner.link.is_none() {
                break;
            }
            let remaining = timeout - elapsed;
            inner = self
                .state_changed
                .wait_timeout(inner, remaining.min(Duration::from_millis(100)))
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        if let Some(pointer) = &pointer {
            pointer.set_loading(false);
        }
    }

    /// Waits for a load that is under way to finish. Returns at once when nothing is loading.
    pub fn wait_until_idle(&self, page: PageId, timeout: Duration) {
        self.wait_until_loaded(page, self.loads_started(page).wrapping_sub(1), timeout);
    }

    /// One DevTools call on a page, waiting up to `timeout` for the answer. Blocks, so call it
    /// off the async runtime.
    pub fn cdp(
        &self,
        page: PageId,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, BrowserError> {
        let id = self.next_cdp_id.fetch_add(1, Ordering::Relaxed);
        let (answer, waiting) = mpsc::channel();
        self.cdp_waiting().insert(id, answer);
        let sent = self.send(
            page,
            PageCommand::Cdp {
                id,
                method: method.to_owned(),
                params,
            },
        );
        if let Err(error) = sent {
            self.cdp_waiting().remove(&id);
            return Err(error);
        }
        match waiting.recv_timeout(timeout) {
            Ok(answer) => answer.map_err(BrowserError::Page),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.cdp_waiting().remove(&id);
                Err(BrowserError::PageTimeout)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(BrowserError::NotRunning),
        }
    }

    /// The size pages get before a view has given one: the size of the area the person sees, in
    /// logical pixels, and its screen's scale. The views give it on every placement.
    #[cfg(test)]
    pub fn set_default_size(&self, width: u32, height: u32, scale: f32) {
        self.lock().view = Some(View {
            width,
            height,
            scale,
        });
    }

    pub fn resize_page(&self, page: PageId, width: u32, height: u32, scale: f32) {
        let view = View {
            width,
            height,
            scale,
        };
        let link = {
            let mut inner = self.lock();
            inner.view = Some(view);
            let created = match inner.pages.get_mut(&page) {
                Some(entry) => {
                    entry.view = Some(view);
                    entry.created
                }
                None => false,
            };
            created.then(|| inner.link.clone()).flatten()
        };
        if let Some(link) = link {
            let _ = link.send(&ToHost::Page {
                page,
                command: PageCommand::Resize {
                    width,
                    height,
                    scale,
                },
            });
        }
    }

    /// Whether the person sees the browser now. The shown page follows it.
    pub fn set_visible(&self, visible: bool) {
        let shown = {
            let mut inner = self.lock();
            inner.visible = visible;
            inner.shown
        };
        if let Some(page) = shown {
            self.apply_visibility(page);
        }
    }

    /// A page an agent works on is painted only while a tool runs on it: a hidden page does not
    /// take clicks. The shown page is governed by `set_visible`, not by this.
    pub fn set_page_working(&self, page: PageId, working: bool) {
        let (link, visible) = {
            let inner = self.lock();
            if !inner.pages.get(&page).is_some_and(|entry| entry.created) {
                return;
            }
            (inner.link.clone(), working || wants_visible(&inner, page))
        };
        if let Some(link) = link {
            let _ = link.send(&ToHost::Page {
                page,
                command: PageCommand::Visible { visible },
            });
        }
    }

    /// A terminal session's agent started or stopped working. Only the page it is in control of
    /// reacts, so the message goes to every page.
    pub fn session_status(&self, session: &str, working: bool) {
        let pointers: Vec<Arc<AgentPointer>> = self
            .lock()
            .pages
            .values()
            .map(|entry| Arc::clone(&entry.pointer))
            .collect();
        let now = Instant::now();
        for pointer in pointers {
            pointer.session_status(session, working, now);
        }
    }

    /// Stops the engine. Safe to call when it is not running.
    pub fn shutdown(&self) {
        self.stopping.store(true, Ordering::Release);
        let link = self.lock().link.take();
        // Dropping the last handle stops the process, which can take a moment.
        drop(link);
        let mut inner = self.lock();
        inner.pages.clear();
        inner.agent_pages.clear();
        inner.shown = None;
        inner.engine = BrowserStatus::Stopped;
        inner.engine_error = None;
        self.publish(&mut inner);
    }
}

/// Whether a page is painted now: the shown page while the person sees the browser, or a page in
/// its own window.
fn wants_visible(inner: &Inner, page: PageId) -> bool {
    inner.pages.get(&page).is_some_and(|entry| entry.detached)
        || (inner.shown == Some(page) && inner.visible)
}

/// The message in a DevTools error object, which looks like `{"code": -32000, "message": "..."}`.
fn error_text(error: &Value) -> String {
    error
        .get("message")
        .and_then(Value::as_str)
        .map_or_else(|| error.to_string(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Recorder {
        states: Mutex<Vec<BrowserState>>,
        pages: Mutex<Vec<Vec<BrowserPageInfo>>>,
        thumbnails: Mutex<Vec<(PageId, String)>>,
        controls: Mutex<Vec<(PageId, Holder)>>,
        released: Mutex<usize>,
    }

    impl BrowserEvents for Recorder {
        fn state_changed(&self, state: &BrowserState) {
            self.states.lock().unwrap().push(state.clone());
        }

        fn pages_changed(&self, pages: &[BrowserPageInfo]) {
            self.pages.lock().unwrap().push(pages.to_vec());
        }

        fn thumbnail_changed(&self, page: PageId, png: &str) {
            self.thumbnails.lock().unwrap().push((page, png.to_owned()));
        }

        fn control_changed(&self, page: PageId, holder: Holder) {
            self.controls.lock().unwrap().push((page, holder));
        }

        fn agent_released(&self) {
            *self.released.lock().unwrap() += 1;
        }
    }

    struct Nowhere;

    impl FrameSink for Nowhere {
        fn frame(&self, _page: PageId, _frame: Frame) {}
    }

    fn service(home: &std::path::Path) -> (Arc<BrowserService>, Arc<Recorder>) {
        let recorder = Arc::new(Recorder::default());
        let service = BrowserService::new(
            home.to_path_buf(),
            Arc::clone(&recorder) as Arc<dyn BrowserEvents>,
            Arc::new(Nowhere),
        );
        (Arc::new(service), recorder)
    }

    fn workspace(path: &str) -> PageOwner {
        PageOwner::Workspace {
            worktree_path: path.to_owned(),
        }
    }

    /// Puts a page in the registry as if the engine had made it.
    fn made_page(service: &BrowserService, owner: PageOwner, url: &str) -> PageId {
        service.put_test_page(owner, url)
    }

    #[test]
    fn opening_without_an_engine_fails_and_says_so() {
        let home = tempfile::tempdir().unwrap();
        let (service, recorder) = service(home.path());
        let error = service.open(Some("example.com")).unwrap_err();
        assert!(matches!(error, BrowserError::EngineMissing(_)), "{error}");
        let state = service.state();
        assert_eq!(state.status, BrowserStatus::Failed);
        assert!(state.error.unwrap().contains("not installed"));
        assert_eq!(
            recorder.states.lock().unwrap().len(),
            1,
            "the interface was told once"
        );
    }

    #[test]
    fn a_bad_address_is_refused_before_anything_starts() {
        let home = tempfile::tempdir().unwrap();
        let (service, recorder) = service(home.path());
        let error = service.open(Some("file:///etc/passwd")).unwrap_err();
        assert!(matches!(error, BrowserError::InvalidAddress));
        assert!(
            recorder.states.lock().unwrap().is_empty(),
            "no engine was looked for"
        );
    }

    #[test]
    fn commands_need_a_running_engine() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        assert!(matches!(
            service.send_shown(PageCommand::Back),
            Err(BrowserError::NotRunning)
        ));
        assert!(matches!(
            service.navigate("example.com"),
            Err(BrowserError::NotRunning)
        ));
        assert!(matches!(
            service.send(7, PageCommand::Back),
            Err(BrowserError::NotRunning)
        ));
    }

    #[test]
    fn a_view_size_given_early_is_remembered() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        service.resize_page(1, 480, 320, 2.0);
        let view = service.lock().view.unwrap();
        assert_eq!((view.width, view.height, view.scale), (480, 320, 2.0));
    }

    #[test]
    fn the_person_holds_the_agents_tab_until_they_give_it_back() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let owner = workspace("/work/a");
        let page = made_page(&service, owner.clone(), "https://example.com/");
        service.lock().agent_pages.insert(owner, page);
        assert_eq!(service.holder_of(page), Holder::Agent);

        service.take_control(page).unwrap();
        assert_eq!(service.holder_of(page), Holder::Person);
        assert!(service.is_shown(page), "the person sees the agent's tab");

        service.hand_back(page).unwrap();
        assert_eq!(service.holder_of(page), Holder::Agent);
        assert!(service.take_returned(page));
        assert!(
            !service.take_returned(page),
            "the agent reads the page once"
        );
    }

    #[test]
    fn only_the_tab_an_agent_uses_can_be_taken() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let owner = workspace("/work/a");
        let agent = made_page(&service, owner.clone(), "https://example.com/");
        let other = made_page(&service, owner.clone(), "https://example.org/");
        service.lock().agent_pages.insert(owner, agent);
        assert!(matches!(
            service.take_control(other),
            Err(BrowserError::NotAgentTab)
        ));
        assert_eq!(service.holder_of(other), Holder::Agent);
    }

    #[test]
    fn taking_a_tab_refuses_the_agent_at_once_but_waits_for_its_call_in_progress() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let owner = workspace("/work/a");
        let page = made_page(&service, owner.clone(), "https://example.com/");
        service.lock().agent_pages.insert(owner, page);
        let turn = service.turn_of(page).unwrap();
        let call_in_progress = turn.lock().unwrap();
        let taker = {
            let service = Arc::clone(&service);
            std::thread::spawn(move || service.take_control(page))
        };
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(service.holder_of(page), Holder::Person);
        assert!(
            !taker.is_finished(),
            "the take waits for the call in progress"
        );
        drop(call_in_progress);
        taker.join().unwrap().unwrap();
    }

    #[test]
    fn what_the_person_types_hides_field_values_until_the_page_loads_again() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let page = made_page(&service, workspace("/work/a"), "https://example.com/");
        assert!(!service.hides_values(page));
        // No engine runs here, so the text is not sent; it is still noted as typed.
        let _ = service.person_input(
            page,
            PageCommand::Text {
                text: "123456".to_owned(),
            },
        );
        assert!(service.hides_values(page));
        service.with_control(page, PageControl::loaded);
        assert!(
            service.hides_values(page),
            "a load the person caused keeps it hidden"
        );
        let load = service.agent_loading(page);
        service.with_control(page, PageControl::loaded);
        drop(load);
        assert!(
            !service.hides_values(page),
            "the agent's own load clears it"
        );
    }

    /// The script of the last hold, as the text the person would edit.
    fn script_of(service: &BrowserService, page: PageId) -> Option<String> {
        service.draft_markdown(page)
    }

    #[test]
    fn what_the_person_types_is_left_out_of_the_script_and_their_steps_are_kept() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let page = made_page(&service, workspace("/work/a"), "https://example.com/login");
        service.assign_agent_page(page).unwrap();
        service.take_control(page).unwrap();
        service.start_recording(page).unwrap();
        let click = PageCommand::MouseClick {
            x: 4,
            y: 5,
            button: lynx_browser_protocol::message::MouseButton::Left,
            pressed: true,
            clicks: 1,
            modifiers: 0,
        };
        let _ = service.person_input(page, click);
        let _ = service.person_input(
            page,
            PageCommand::Text {
                text: "hunter2".to_owned(),
            },
        );
        service.stop_recording(page).unwrap();
        service.hand_back(page).unwrap();

        let script = script_of(&service, page).expect("the stopped recording's draft");
        assert!(script.contains("1. Open example.com\n"), "{script}");
        assert!(script.contains("2. Click\n"), "{script}");
        assert!(script.contains("3. Type (text not kept)\n"), "{script}");
        assert!(!script.contains("hunter2"), "{script}");
    }

    #[test]
    fn what_the_agent_holds_is_never_kept_as_a_script() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let page = made_page(&service, workspace("/work/a"), "https://example.com/");
        service.assign_agent_page(page).unwrap();
        let _ = service.person_input(
            page,
            PageCommand::Text {
                text: "typed while the agent holds".to_owned(),
            },
        );
        service.hand_back(page).unwrap();
        assert!(script_of(&service, page).is_none());
    }

    #[test]
    fn the_persons_own_navigation_keeps_the_page_hidden_until_the_agent_loads_it() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let page = made_page(&service, workspace("/work/a"), "https://example.com/");
        service.show_page(page).unwrap();
        assert!(!service.hides_values(page));

        // No engine runs here, so the address is not sent; it is still noted as the person's.
        let _ = service.navigate("example.com/private?token=1");
        assert!(service.hides_values(page));
    }

    #[test]
    fn only_the_person_starts_a_recording_and_taking_the_tab_starts_none() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let page = made_page(&service, workspace("/work/a"), "https://example.com/");
        service.assign_agent_page(page).unwrap();
        assert!(matches!(
            service.start_recording(page),
            Err(BrowserError::NotHeldByPerson)
        ));

        service.take_control(page).unwrap();
        assert!(
            !service.is_recording(page),
            "taking the tab records nothing by itself"
        );
        service.start_recording(page).unwrap();
        assert!(service.is_recording(page));
        service.discard_recording(page).unwrap();
        assert!(!service.is_recording(page));
        assert!(script_of(&service, page).is_none());
    }

    #[test]
    fn sharing_the_tab_lets_the_agent_read_it_again() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let page = made_page(&service, workspace("/work/a"), "https://example.com/");
        service.show_page(page).unwrap();
        let _ = service.person_input(
            page,
            PageCommand::Text {
                text: "typed".to_owned(),
            },
        );
        assert!(service.hides_values(page));
        service.share_page(page).unwrap();
        assert!(!service.hides_values(page));
    }

    #[test]
    fn a_page_the_person_loads_while_holding_it_stays_private_until_the_agent_navigates() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let page = made_page(&service, workspace("/work/a"), "https://example.com/");
        service.assign_agent_page(page).unwrap();
        service.take_control(page).unwrap();
        service.with_control(page, PageControl::loaded);
        assert!(service.hides_values(page));
        service.hand_back(page).unwrap();

        let load = service.agent_loading(page);
        service.with_control(page, PageControl::loaded);
        drop(load);
        assert!(!service.hides_values(page));
    }

    #[test]
    fn a_closed_tab_keeps_no_script() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let page = made_page(&service, workspace("/work/a"), "https://example.com/");
        service.assign_agent_page(page).unwrap();
        service.take_control(page).unwrap();
        service.start_recording(page).unwrap();
        service.stop_recording(page).unwrap();
        service.hand_back(page).unwrap();
        assert!(script_of(&service, page).is_some());

        service.lock().pages.remove(&page);
        assert!(script_of(&service, page).is_none());
    }

    #[test]
    fn what_the_page_said_during_the_hold_is_dropped_when_the_tab_comes_back() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let page = made_page(&service, workspace("/work/a"), "https://example.com/");
        service.assign_agent_page(page).unwrap();
        service.take_control(page).unwrap();
        let said = serde_json::json!({ "entry": { "level": "error", "text": "echo-of-input" } });
        service.log_of(page).apply_event("Log.entryAdded", &said);
        let before = service
            .log_of(page)
            .console_text(super::super::page_log::Level::Debug, 50);
        assert!(before.contains("echo-of-input"), "{before}");

        service.hand_back(page).unwrap();
        let after = service
            .log_of(page)
            .console_text(super::super::page_log::Level::Debug, 50);
        assert!(!after.contains("echo-of-input"), "{after}");
    }

    #[test]
    fn the_interface_hears_each_hand_over_and_the_agent_loses_its_mark() {
        let home = tempfile::tempdir().unwrap();
        let (service, recorder) = service(home.path());
        let page = made_page(&service, workspace("/work/a"), "https://example.com/");
        service.assign_agent_page(page).unwrap();

        service.take_control(page).unwrap();
        service.take_control(page).unwrap();
        assert_eq!(
            service.lock().page_list()[0].holder,
            Holder::Person,
            "a reload of the list shows who holds the tab"
        );
        service.hand_back(page).unwrap();

        assert_eq!(
            *recorder.controls.lock().unwrap(),
            vec![(page, Holder::Person), (page, Holder::Agent)],
            "taking it twice tells the interface once"
        );
        assert_eq!(*recorder.released.lock().unwrap(), 1);
        assert_eq!(service.lock().page_list()[0].holder, Holder::Agent);
    }

    #[test]
    fn the_agent_tab_cannot_move_while_the_person_holds_it() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let owner = workspace("/work/a");
        let agent = made_page(&service, owner.clone(), "https://example.com/");
        let other = made_page(&service, owner, "https://example.org/");
        service.assign_agent_page(agent).unwrap();
        service.take_control(agent).unwrap();

        assert!(matches!(
            service.assign_agent_page(other),
            Err(BrowserError::HeldByPerson)
        ));
        service.hand_back(agent).unwrap();
        service.assign_agent_page(other).unwrap();
        assert_eq!(service.holder_of(agent), Holder::Agent);
    }

    #[test]
    fn a_closed_tab_cannot_be_taken_or_given_back() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let page = made_page(&service, workspace("/work/a"), "https://example.com/");
        service.assign_agent_page(page).unwrap();
        // The engine closing the tab takes its page out of the registry.
        service.lock().pages.remove(&page);

        assert!(matches!(
            service.take_control(page),
            Err(BrowserError::NotRunning)
        ));
        assert!(matches!(
            service.hand_back(page),
            Err(BrowserError::NotRunning)
        ));
    }

    #[test]
    fn pages_are_listed_with_their_owner_in_the_order_made() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let first = made_page(&service, workspace("/a"), "https://a.test/");
        let second = made_page(&service, PageOwner::Bot { id: "b".into() }, "");
        let pages = service.pages();
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].id, first);
        assert_eq!(pages[0].owner, workspace("/a"));
        assert_eq!(pages[0].url, "https://a.test/");
        assert_eq!(pages[1].id, second);
        assert_eq!(pages[1].owner, PageOwner::Bot { id: "b".into() });
    }

    #[test]
    fn showing_a_page_makes_it_the_one_the_person_sees() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let page = made_page(&service, workspace("/a"), "https://a.test/");
        assert_eq!(service.state().page, None);
        service.lock().shown = Some(page);
        assert!(service.is_shown(page));
        assert_eq!(service.state().page, Some(page));
        assert_eq!(service.state().url, "https://a.test/");
    }

    #[test]
    fn showing_a_page_that_does_not_exist_is_refused() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        assert!(matches!(
            service.show_page(9),
            Err(BrowserError::NotRunning)
        ));
    }

    #[test]
    fn a_page_closed_by_the_engine_is_forgotten_and_no_longer_shown() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let page = made_page(&service, workspace("/a"), "");
        {
            let mut inner = service.lock();
            inner.agent_pages.insert(workspace("/a"), page);
            inner.shown = Some(page);
        }
        service.on_link_event(LinkEvent::Message(FromHost::PageClosed { page }), None);
        assert!(service.pages().is_empty());
        assert_eq!(service.state().page, None);
        assert!(service.turn_of(page).is_none());
    }

    #[test]
    fn a_thumbnail_is_kept_per_page_and_told_to_the_interface() {
        let home = tempfile::tempdir().unwrap();
        let (service, recorder) = service(home.path());
        let page = made_page(&service, workspace("/a"), "");
        service.store_thumbnail(page, "AAAA");
        assert_eq!(
            service.thumbnails(),
            vec![BrowserThumbnail {
                page,
                png: "AAAA".into()
            }]
        );
        assert_eq!(
            recorder.thumbnails.lock().unwrap().as_slice(),
            &[(page, "AAAA".to_owned())]
        );
    }

    #[test]
    fn the_list_is_told_when_it_changes_and_not_otherwise() {
        let home = tempfile::tempdir().unwrap();
        let (service, recorder) = service(home.path());
        {
            let mut inner = service.lock();
            service.publish(&mut inner);
        }
        assert!(recorder.pages.lock().unwrap().is_empty());
        made_page(&service, workspace("/a"), "");
        {
            let mut inner = service.lock();
            service.publish(&mut inner);
            service.publish(&mut inner);
        }
        assert_eq!(recorder.pages.lock().unwrap().len(), 1);
    }

    // Needs the engine installed under the real Lynx home (`bun run browser:engine`). Run with
    // `cargo test -p lynx-ide the_service_drives_a_real_engine -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the installed browser engine"]
    fn the_service_drives_a_real_engine() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::AtomicUsize;

        struct Counting(Arc<AtomicUsize>);
        impl FrameSink for Counting {
            fn frame(&self, _page: PageId, frame: Frame) {
                assert_eq!(
                    frame.pixels.len(),
                    frame.width as usize * frame.height as usize * 4
                );
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }

        // A page server of our own: nothing here depends on the internet.
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in server.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut stream = stream;
                    let mut request = [0u8; 2048];
                    let read = stream.read(&mut request).unwrap_or(0);
                    let request = String::from_utf8_lossy(&request[..read]);
                    let title = if request.starts_with("GET /second") {
                        "Second"
                    } else {
                        "Hello from Lynx"
                    };
                    let body = format!(
                        "<!doctype html><title>{title}</title><body style='background:#fff'><h1>{title}</h1>"
                    );
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                });
            }
        });

        let home = std::env::var_os("LYNX_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap()).join(".lynx"));
        let frames = Arc::new(AtomicUsize::new(0));
        let recorder = Arc::new(Recorder::default());
        let service = Arc::new(BrowserService::new(
            home,
            Arc::clone(&recorder) as Arc<dyn BrowserEvents>,
            Arc::new(Counting(Arc::clone(&frames))),
        ));

        let wait_until = |what: &str, condition: &dyn Fn() -> bool| {
            let started = Instant::now();
            while !condition() {
                assert!(
                    started.elapsed() < Duration::from_secs(15),
                    "timed out waiting for {what}"
                );
                std::thread::sleep(Duration::from_millis(25));
            }
        };

        // The size is given before the engine exists, and must reach it once it does.
        service.set_default_size(400, 300, 1.0);
        service
            .new_page(workspace("/test"), Some(&format!("127.0.0.1:{port}")))
            .expect("the engine starts");
        let state = service.state();
        assert_eq!(state.status, BrowserStatus::Running);

        wait_until("the first page", &|| {
            service.state().title == "Hello from Lynx"
        });
        wait_until("frames", &|| frames.load(Ordering::Relaxed) > 0);
        let state = service.state();
        assert!(
            state.url.starts_with(&format!("http://127.0.0.1:{port}")),
            "{}",
            state.url
        );

        service
            .navigate(&format!("127.0.0.1:{port}/second"))
            .unwrap();
        wait_until("the second page", &|| service.state().title == "Second");
        wait_until("history", &|| service.state().can_go_back);

        service.send_shown(PageCommand::Back).unwrap();
        wait_until("going back", &|| service.state().title == "Hello from Lynx");

        assert!(
            recorder
                .states
                .lock()
                .unwrap()
                .iter()
                .any(|state| state.status == BrowserStatus::Starting),
            "the interface saw the engine start"
        );

        service.shutdown();
        assert_eq!(service.state().status, BrowserStatus::Stopped);
        assert!(matches!(
            service.send_shown(PageCommand::Back),
            Err(BrowserError::NotRunning)
        ));
    }

    #[test]
    fn a_tab_detached_leaves_the_main_view_and_comes_back_on_attach() {
        let home = tempfile::tempdir().unwrap();
        let (service, recorder) = service(home.path());
        let first = made_page(&service, workspace("/a"), "https://a.test/");
        let second = made_page(&service, workspace("/a"), "https://b.test/");
        service.lock().shown = Some(first);

        service.detach_page(first).unwrap();
        assert!(service.is_detached(first));
        let main = service.state();
        assert_eq!(
            main.page,
            Some(first),
            "the main view still has it selected"
        );
        assert!(main.detached, "and says it is in a window");
        let window = service.state_of(first);
        assert_eq!(window.url, "https://a.test/");
        assert!(window.detached, "its own state says it is in a window");
        assert!(
            recorder
                .states
                .lock()
                .unwrap()
                .iter()
                .any(|state| state.page == Some(first) && state.detached),
            "the window of the tab is told about its state"
        );

        // Another tab goes to the main view and leaves the window alone.
        service.show_page(second).unwrap();
        assert_eq!(service.state().page, Some(second));
        assert!(service.is_detached(first));

        // Asking for the detached tab selects it, and leaves it in its window.
        let asked = service.show_page(first).unwrap();
        assert!(asked.detached);
        assert_eq!(service.state().page, Some(first));
        assert!(service.is_detached(first));

        service.attach_page(first).unwrap();
        assert_eq!(service.state().page, Some(first));
        assert!(!service.is_detached(first));
    }

    #[test]
    fn a_tab_of_the_person_can_become_the_tab_the_agents_use() {
        let home = tempfile::tempdir().unwrap();
        let (service, recorder) = service(home.path());
        let agents = made_page(&service, workspace("/a"), "https://agent.test/");
        let mine = made_page(&service, workspace("/a"), "https://mine.test/");
        let elsewhere = made_page(&service, workspace("/b"), "https://other.test/");
        service.lock().agent_pages.insert(workspace("/a"), agents);

        let flags = |service: &BrowserService| {
            service
                .pages()
                .iter()
                .map(|page| (page.id, page.agent_page))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            flags(&service),
            vec![(agents, true), (mine, false), (elsewhere, false)]
        );

        service.assign_agent_page(mine).unwrap();

        // The worktree's agents moved to the tab; the old one is an ordinary tab still open, and
        // another worktree's tabs are left alone.
        assert_eq!(
            flags(&service),
            vec![(agents, false), (mine, true), (elsewhere, false)]
        );
        assert_eq!(
            service.lock().agent_pages.get(&workspace("/a")),
            Some(&mine)
        );
        assert!(
            recorder
                .pages
                .lock()
                .unwrap()
                .last()
                .is_some_and(|pages| pages.iter().any(|page| page.id == mine && page.agent_page)),
            "the interface is told"
        );
    }

    #[test]
    fn a_tab_that_does_not_exist_cannot_be_the_agents() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        assert!(matches!(
            service.assign_agent_page(9),
            Err(BrowserError::NotRunning)
        ));
    }

    #[test]
    fn two_tabs_can_each_be_in_their_own_window() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        let first = made_page(&service, workspace("/a"), "");
        let second = made_page(&service, workspace("/a"), "");
        service.lock().shown = Some(first);
        service.detach_page(first).unwrap();
        service.show_page(second).unwrap();
        service.detach_page(second).unwrap();
        assert!(service.is_detached(first) && service.is_detached(second));
        assert_eq!(
            service.state().page,
            Some(second),
            "the main view keeps the last one selected, as a notice"
        );
        assert_eq!(
            service.pages().iter().filter(|page| page.detached).count(),
            2
        );
    }

    #[test]
    fn shutting_down_when_nothing_runs_is_harmless() {
        let home = tempfile::tempdir().unwrap();
        let (service, _) = service(home.path());
        service.shutdown();
        service.shutdown();
        assert_eq!(service.state().status, BrowserStatus::Stopped);
    }
}
