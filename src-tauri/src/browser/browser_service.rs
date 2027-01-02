//! Owns the browser engine process and what Lynx knows about its pages. The engine starts when a
//! page is first needed and stops with the app; if it goes away on its own, the state says so and
//! the next use starts a new one. Every page has an owner (see `page_owner.rs`). The person sees
//! one page at a time, the shown page; an agent works on the page its owner uses.

#[path = "surface.rs"]
pub(crate) mod surface;
mod surface_access;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use lynx_browser_protocol::link::{HostLink, LinkEvent};
use lynx_browser_protocol::message::{
    EditCommand, FromHost, KeyKind, PageCommand, PageEvent, PageId, ToHost,
};

use crate::persistence::AppDatabase;
use crate::team::team_model::TeamMember;
use crate::unix_secs::UnixSecs;

use super::agent_pointer::{AgentPointer, Controller, CursorShape, Sweep};
use super::browser_error::BrowserError;
use super::browser_history::{
    BrowserHistoryEntry, history_address, history_title, valid_history_profile_key,
};
use super::browser_registry::{
    BrowserInstanceInfo, BrowserInstanceRow, BrowserRegistry, BrowserRegistrySnapshot,
    BrowserTabInfo, BrowserTabRow, BrowserTabState, PageViewport, persisted_address,
};
use super::browser_state::{BrowserPageInfo, BrowserState, BrowserStatus, BrowserThumbnail};
use super::engine_files::{self, EngineStatus};
use super::engine_install_error::EngineInstallError;
use super::engine_installer::{EngineInstallLock, EngineProgress, install};
use super::engine_link::{EngineLink, RemoteEngines};
use super::engine_location::locate;
use super::engine_manifest::manifest_url;
use super::page_control::{Holder, PageControl};
use super::page_log::PageLog;
use super::page_owner::{PageOwner, SessionOwners};
use super::page_thumbnail;
use super::remote_link::{RemoteEvent, RemoteLink};
use super::web_address::normalize;
use crate::agents::hook_hub::ToolHandler;
use crate::remote::server_connection::Endpoint;
use lynx_browser_protocol::remote::HostTool;
use lynx_core::chat::conversation_key::SessionKey;

/// The bot of a host that `session` is a conversation of; its pages are its own, not a worktree's.
fn host_owner(host_id: &str, session: &str) -> Option<PageOwner> {
    match session.parse::<SessionKey>() {
        Ok(key @ SessionKey::Thread { .. }) => Some(PageOwner::Bot {
            id: format!("{}@{host_id}", key.bot()),
        }),
        _ => None,
    }
}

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

impl BrowserService {
    /// The person shares the page with the agent: it may read the page again.
    pub fn share_page(&self, page: PageId) -> Result<(), BrowserError> {
        self.with_control(page, PageControl::share)
            .ok_or(BrowserError::NotRunning)?;
        let mut inner = self.lock();
        self.publish(&mut inner);
        Ok(())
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

    /// The owner of a tab.
    pub fn owner_of(&self, page: PageId) -> Option<PageOwner> {
        self.lock()
            .pages
            .get(&page)
            .map(|entry| entry.owner.clone())
    }

    /// The team member whose worker runs in `session`, if any. Reads the team from the database on
    /// each call, so a session that ends or is reassigned is seen at once.
    pub(crate) fn team_member_for_session(&self, session: &str) -> Option<TeamMember> {
        let database = self.database.as_ref()?;
        database
            .team_members()
            .ok()?
            .into_iter()
            .find(|member| member.session_id.as_deref() == Some(session))
    }

    /// A real team member by its id, if one exists.
    pub(crate) fn team_member(&self, member_id: &str) -> Option<TeamMember> {
        let database = self.database.as_ref()?;
        database
            .team_members()
            .ok()?
            .into_iter()
            .find(|member| member.id == member_id)
    }

    /// Whether two worktree paths name the same directory. Both are canonicalized when they exist,
    /// so a symlinked checkout and its target count as one.
    pub(crate) fn same_worktree(&self, first: &str, second: &str) -> bool {
        if first == second {
            return true;
        }
        matches!(
            (std::fs::canonicalize(first), std::fs::canonicalize(second)),
            (Ok(first), Ok(second)) if first == second
        )
    }

    /// The tab a session selected when it has no explicit tab id. Selection alone never grants
    /// access; every use revalidates ownership or a live share.
    pub(crate) fn session_tab(&self, session: &str) -> Option<String> {
        self.lock().session_tabs.get(session).cloned()
    }

    pub(crate) fn bind_session_tab(&self, session: &str, tab_id: &str) {
        self.lock()
            .session_tabs
            .insert(session.to_owned(), tab_id.to_owned());
    }

    pub(crate) fn unbind_session_tab(&self, session: &str, tab_id: &str) {
        let mut inner = self.lock();
        if inner
            .session_tabs
            .get(session)
            .is_some_and(|linked| linked == tab_id)
        {
            inner.session_tabs.remove(session);
        }
    }

    /// Whether this session created `instance` for itself. A session may have several browsers.
    pub(crate) fn session_owns_instance(&self, session: &str, instance_id: &str) -> bool {
        self.lock()
            .session_instances
            .get(session)
            .is_some_and(|owned| owned.contains(instance_id))
    }

    pub(crate) fn bind_session_instance(&self, session: &str, instance_id: &str) {
        self.lock()
            .session_instances
            .entry(session.to_owned())
            .or_default()
            .insert(instance_id.to_owned());
    }

    pub(crate) fn unbind_session_instance(&self, session: &str, instance_id: &str) {
        let mut inner = self.lock();
        let empty = match inner.session_instances.get_mut(session) {
            Some(owned) => {
                owned.remove(instance_id);
                owned.is_empty()
            }
            None => false,
        };
        if empty {
            inner.session_instances.remove(session);
        }
    }

    /// Whether this session created the tab, as opposed to a tab a person added to its browser or
    /// a tab another member shared with it.
    pub(crate) fn tab_owned_by(&self, tab_id: &str, session: &str) -> bool {
        self.lock()
            .tab_owners
            .get(tab_id)
            .is_some_and(|owner| owner == session)
    }

    pub(crate) fn bind_tab_owner(&self, tab_id: &str, session: &str) {
        let mut inner = self.lock();
        inner
            .tab_owners
            .insert(tab_id.to_owned(), session.to_owned());
        self.publish(&mut inner);
    }

    /// The logical tab bound to a live page, if any. Used to revalidate access without hydrating.
    pub(crate) fn tab_id_of_page(&self, page: PageId) -> Option<String> {
        self.lock()
            .registry
            .tab_id_for_page(page)
            .map(str::to_owned)
    }

    /// Lets a real member of the tab's worktree use it, until the share is revoked or either
    /// session ends. The share is bound to the member's current session, never to future ones.
    pub(crate) fn grant_tab_access(&self, tab_id: &str, member_id: &str) {
        let session_id = self
            .team_member(member_id)
            .and_then(|member| member.session_id);
        let mut inner = self.lock();
        if let Some(grant) = inner
            .tab_grants
            .iter_mut()
            .find(|grant| grant.tab_id.as_str() == tab_id && grant.member_id.as_str() == member_id)
        {
            grant.session_id = session_id;
        } else {
            inner.tab_grants.push(TabGrant {
                tab_id: tab_id.to_owned(),
                member_id: member_id.to_owned(),
                session_id,
            });
        }
        self.publish(&mut inner);
    }

    /// Revokes a share and clears only its target session's selection of that tab, so other
    /// authorized members keep working. If the tab stops being an agent tab, a stuck person hold
    /// is released.
    pub(crate) fn revoke_tab_access(&self, tab_id: &str, member_id: &str) {
        let fallback_session = self
            .team_member(member_id)
            .and_then(|member| member.session_id);
        let mut inner = self.lock();
        let mut target_sessions: Vec<String> = inner
            .tab_grants
            .iter()
            .filter(|grant| {
                grant.tab_id.as_str() == tab_id && grant.member_id.as_str() == member_id
            })
            .filter_map(|grant| grant.session_id.clone())
            .collect();
        if let Some(session) = fallback_session {
            target_sessions.push(session);
        }
        inner.tab_grants.retain(|grant| {
            !(grant.tab_id.as_str() == tab_id && grant.member_id.as_str() == member_id)
        });
        let owner = inner.tab_owners.get(tab_id).cloned();
        inner.session_tabs.retain(|session, selected| {
            selected.as_str() != tab_id
                || owner.as_deref() == Some(session.as_str())
                || !target_sessions
                    .iter()
                    .any(|target| target.as_str() == session.as_str())
        });
        let released = release_stuck_holder(&mut inner, tab_id);
        self.publish(&mut inner);
        drop(inner);
        if let Some(page) = released {
            self.events.control_changed(page, Holder::Agent);
        }
    }

    /// Whether this exact session holds the share of the tab; an unbound grant is claimed by the
    /// first session that uses it and stays bound to it.
    pub(crate) fn tab_granted_to_session(
        &self,
        tab_id: &str,
        member_id: &str,
        session: &str,
    ) -> bool {
        let mut inner = self.lock();
        let Some(grant) = inner
            .tab_grants
            .iter_mut()
            .find(|grant| grant.tab_id.as_str() == tab_id && grant.member_id.as_str() == member_id)
        else {
            return false;
        };
        match grant.session_id.clone() {
            Some(bound) => bound == session,
            None => {
                grant.session_id = Some(session.to_owned());
                true
            }
        }
    }

    /// The members a tab is shared with right now, for the interface's per-tab assignment list.
    pub fn tab_shared_with(&self, tab_id: &str) -> Vec<String> {
        let mut members: Vec<String> = self
            .lock()
            .tab_grants
            .iter()
            .filter(|grant| grant.tab_id.as_str() == tab_id)
            .map(|grant| grant.member_id.clone())
            .collect();
        members.sort();
        members.dedup();
        members
    }

    /// Drops everything a finished session held: its selections, its browsers, the tabs it owned
    /// and the shares it was given or made on those tabs. Works even after the member is gone from
    /// the database, because the session binding and ownership are in memory.
    pub(crate) fn forget_session(&self, session: &str) {
        let member_id = self
            .team_member_for_session(session)
            .map(|member| member.id);
        let mut inner = self.lock();
        inner.session_tabs.remove(session);
        inner.session_instances.remove(session);
        let owned_tabs: Vec<String> = inner
            .tab_owners
            .iter()
            .filter(|(_, owner)| owner.as_str() == session)
            .map(|(tab, _)| tab.clone())
            .collect();
        let mut affected_tabs = owned_tabs.clone();
        for grant in &inner.tab_grants {
            if grant.session_id.as_deref() == Some(session)
                || member_id
                    .as_deref()
                    .is_some_and(|id| grant.member_id.as_str() == id)
            {
                affected_tabs.push(grant.tab_id.clone());
            }
        }
        for tab_id in &owned_tabs {
            inner.tab_owners.remove(tab_id);
        }
        inner.tab_grants.retain(|grant| {
            !owned_tabs.iter().any(|tab| tab == &grant.tab_id)
                && grant.session_id.as_deref() != Some(session)
                && !member_id
                    .as_deref()
                    .is_some_and(|id| grant.member_id.as_str() == id)
        });
        inner.session_tabs.retain(|_, selected| {
            !owned_tabs
                .iter()
                .any(|tab| tab.as_str() == selected.as_str())
        });
        affected_tabs.sort();
        affected_tabs.dedup();
        let released: Vec<PageId> = affected_tabs
            .iter()
            .filter_map(|tab_id| release_stuck_holder(&mut inner, tab_id))
            .collect();
        self.publish(&mut inner);
        drop(inner);
        for page in released {
            self.events.control_changed(page, Holder::Agent);
        }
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
/// The windowless paint rates CEF accepts.
const MIN_FRAME_RATE: u32 = 1;
const MAX_FRAME_RATE: u32 = 60;
/// The profile id whose request context stays in memory.
const TEMPORARY_PROFILE_ID: &str = "temporary";
/// How many closed tabs each instance can reopen, newest first.
const MAX_CLOSED_TABS: usize = 20;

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
    /// An engine install on a host moved on.
    fn engine_progress(&self, _progress: EngineProgress) {}
    /// The person's clipboard, for pages on a machine that does not have it.
    fn clipboard_read(&self) -> Option<String> {
        None
    }
    fn clipboard_write(&self, _text: String) {}

    /// Who may act on a page changed: the person took it, or gave it back.
    fn control_changed(&self, _page: PageId, _holder: Holder) {}

    /// Logical instances, tabs, order, selection or persisted tab metadata changed.
    fn registry_changed(&self, _instances: &[BrowserInstanceInfo]) {}

    /// One logical tab's per-page state changed, or it was opened.
    fn tab_state_changed(&self, _state: &BrowserTabState) {}
}

/// Where frames go to be shown. Called on the link's thread, so it must not block.
pub trait FrameSink: Send + Sync + 'static {
    /// A frame of `page`: the shown page, or a page in its own window.
    fn frame(&self, page: PageId, frame: Frame);

    /// An agent's pointer or control changed, so the view must repaint and keep animating.
    fn pointer_changed(&self) {}
}

#[derive(Clone, Copy, PartialEq)]
struct View {
    width: u32,
    height: u32,
    scale: f32,
}

/// One page of the engine, as Lynx knows it.
struct Page {
    owner: PageOwner,
    /// The stable logical tab this live page is bound to, when the registry knows it.
    tab_id: Option<String>,
    /// Opaque SHA-256 identity of the page's owner and profile, sent to the host.
    profile_key: String,
    /// Whether the profile uses an in-memory request context.
    temporary: bool,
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
    /// An explicit engine viewport for this page, set by a tool. When set, the engine keeps this
    /// size across surface resizes; the surface still transports frames at its canvas size.
    viewport: Option<PageViewport>,
    /// The windowless frame rate last sent to the engine for this page.
    frame_rate: u32,
    /// The frame rate budget last requested by a surface view of this page.
    surface_fps: Option<u32>,
    /// The page zoom percentage last requested, 100 by default.
    zoom_percent: f64,
    /// Whether the page audio is muted.
    muted: bool,
    /// Who may act on the page: the agent, or the person who took it over.
    control: PageControl,
    /// The harness of the agent in control of the page, while it is.
    agent: Option<String>,
    /// The last picture of the page, as base64 PNG, and when it was made.
    thumbnail: Option<String>,
    thumbnail_at: Option<Instant>,
    /// The bot thread the tab is linked to, once that thread has used it. A tab belongs to one thread.
    thread: Option<String>,
    /// Canonical address of the last effective visit recorded for this live page.
    last_history_url: Option<String>,
}

impl Page {
    fn engine_view(&self) -> Option<View> {
        self.viewport
            .map(|viewport| View {
                width: viewport.width,
                height: viewport.height,
                scale: viewport.device_scale_factor,
            })
            .or(self.view)
    }

    #[cfg(test)]
    fn new(owner: PageOwner, tab_id: Option<String>) -> Self {
        Self::new_for_profile(owner, tab_id, "default")
    }

    fn new_for_profile(owner: PageOwner, tab_id: Option<String>, profile_id: &str) -> Self {
        let profile_key = profile_key_for(&owner, profile_id);
        let temporary = profile_id == TEMPORARY_PROFILE_ID;
        let mut control = PageControl::default();
        // A personal page starts held by the person: no agent may act on it.
        if owner.is_personal() {
            control.take();
        }
        Self {
            owner,
            tab_id,
            profile_key,
            temporary,
            created: false,
            content: BrowserState::default(),
            loads_started: 0,
            log: Arc::new(PageLog::default()),
            pointer: Arc::new(AgentPointer::default()),
            turn: Arc::new(Mutex::new(())),
            watching: Arc::new(AtomicBool::new(false)),
            control,
            agent: None,
            thumbnail: None,
            thumbnail_at: None,
            thread: None,
            detached: false,
            view: None,
            viewport: None,
            frame_rate: MAX_FRAME_RATE,
            surface_fps: None,
            zoom_percent: 100.0,
            muted: false,
            last_history_url: None,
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
            agent_reads_page: !self.owner.is_personal() && !self.control.hides_values(),
        }
    }
}

struct Inner {
    /// Always there: it knows which engine each page is on.
    link: Option<Arc<EngineLink>>,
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
    /// Persistent logical instances and tabs, with the live page bindings of this run.
    registry: BrowserRegistry,
    /// The logical instance list the interface was last told about.
    published_registry: Vec<BrowserInstanceInfo>,
    /// The per-tab state the interface was last told about, by stable tab id.
    published_tab_states: HashMap<String, BrowserTabState>,
    /// Closed tabs per instance, for the person to reopen. In-memory only, newest last.
    closed_tabs: HashMap<String, Vec<ClosedTab>>,
    /// The tab each agent session selected, when the session has its own browsers. In-memory only.
    /// Selection is a pointer, never an authorization.
    session_tabs: HashMap<String, String>,
    /// Every browser an agent session created for itself. In-memory only.
    session_instances: HashMap<String, HashSet<String>>,
    /// The session that created each tab of an agent browser, for per-tab ownership.
    tab_owners: HashMap<String, String>,
    /// Tabs an orchestrator shared with other real members of its worktree. Ephemeral.
    tab_grants: Vec<TabGrant>,
}

/// A tab one member of a worktree may use at another member's invitation. The share is bound to
/// the target member's session when it is given (or on its first use), so a later session of the
/// same member never inherits an old share.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TabGrant {
    tab_id: String,
    member_id: String,
    session_id: Option<String>,
}

#[derive(Debug, Clone)]
struct ClosedTab {
    url: String,
    title: String,
    profile_id: String,
}

impl Inner {
    /// The state of the engine, and of `page`'s content when there is one.
    fn describe(&self, page: Option<PageId>) -> BrowserState {
        let content = page
            .and_then(|page| self.pages.get(&page))
            .map(|page| page.content.clone())
            .unwrap_or_default();
        // A page on a host does not depend on the engine of this computer.
        let remote = page.is_some_and(|page| {
            self.link
                .as_ref()
                .is_some_and(|link| link.remote(page).is_some())
        });
        BrowserState {
            status: if remote {
                BrowserStatus::Running
            } else {
                self.engine
            },
            url: content.url,
            title: content.title,
            loading: content.loading,
            can_go_back: content.can_go_back,
            can_go_forward: content.can_go_forward,
            error: self
                .engine_error
                .clone()
                .filter(|_| !remote)
                .or(content.error),
            detached: page
                .is_some_and(|id| self.pages.get(&id).is_some_and(|entry| entry.detached)),
            page,
        }
    }

    /// Whether a live page belongs to a tab an agent may act on: the legacy owner agent page, an
    /// explicitly assigned tab, a worker-created tab or a shared tab. Personal pages never are.
    fn page_is_agent(&self, page: PageId) -> bool {
        let Some(entry) = self.pages.get(&page) else {
            return false;
        };
        if entry.owner.is_personal() {
            return false;
        }
        let Some(tab_id) = self.registry.tab_id_for_page(page) else {
            return self.agent_pages.get(&entry.owner) == Some(&page);
        };
        let Some(tab) = self.registry.tab(tab_id) else {
            return false;
        };
        let Some(instance) = self.registry.instance(&tab.instance_id) else {
            return false;
        };
        tab_agent_page(self, tab, instance, Some(page))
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

fn typed_by_person(inner: &mut Inner, page: PageId) -> bool {
    let Some(entry) = inner.pages.get_mut(&page) else {
        return false;
    };
    let before = entry.control.hides_values();
    entry.control.typed_by_person();
    !before && entry.control.hides_values()
}

fn now_secs() -> u32 {
    UnixSecs::now().get()
}

fn validate_owner(owner: &PageOwner) -> Result<(), BrowserError> {
    match owner {
        PageOwner::Personal => Ok(()),
        PageOwner::Workspace { worktree_path } if !worktree_path.trim().is_empty() => Ok(()),
        PageOwner::Bot { id } if !id.trim().is_empty() => Ok(()),
        PageOwner::Workspace { .. } | PageOwner::Bot { .. } => Err(BrowserError::InvalidOwner),
    }
}

/// An opaque SHA-256 identity for an owner and its logical profile. Each field is length-prefixed
/// and domain-separated, so distinct owners or profile names can never serialize to the same bytes.
pub(crate) fn profile_key_for(owner: &PageOwner, profile_id: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(b"lynx-browser-profile-v1\0");
    match owner {
        PageOwner::Personal => {
            hash.update(b"personal\0");
        }
        PageOwner::Workspace { worktree_path } => {
            hash.update(b"workspace\0");
            hash.update((worktree_path.len() as u64).to_be_bytes());
            hash.update(worktree_path.as_bytes());
        }
        PageOwner::Bot { id } => {
            hash.update(b"bot\0");
            hash.update((id.len() as u64).to_be_bytes());
            hash.update(id.as_bytes());
        }
    }
    hash.update(b"\0profile\0");
    hash.update((profile_id.len() as u64).to_be_bytes());
    hash.update(profile_id.as_bytes());
    format!("{:x}", hash.finalize())
}

fn remember_closed_tab(inner: &mut Inner, instance_id: &str, tab: ClosedTab) {
    let stack = inner.closed_tabs.entry(instance_id.to_owned()).or_default();
    if stack.len() >= MAX_CLOSED_TABS {
        let overflow = stack.len() + 1 - MAX_CLOSED_TABS;
        stack.drain(..overflow);
    }
    stack.push(tab);
}

fn restore_closed_tab(inner: &mut Inner, instance_id: &str, tab: ClosedTab) {
    if inner.registry.instance(instance_id).is_some() {
        remember_closed_tab(inner, instance_id, tab);
    }
}

/// Whether a tab is an agent tab of its owner's browser: explicitly assigned, the owner's legacy
/// agent page, created by a worker session, or shared with another member. The legacy global
/// assignment is kept apart and never promoted by the per-tab checks.
fn tab_agent_page(
    inner: &Inner,
    tab: &BrowserTabRow,
    instance: &BrowserInstanceRow,
    page: Option<PageId>,
) -> bool {
    if instance.owner.is_personal() {
        return false;
    }
    if instance.agent_tab_id.as_deref() == Some(tab.id.as_str()) {
        return true;
    }
    if page.is_some_and(|page| inner.agent_pages.get(&instance.owner) == Some(&page)) {
        return true;
    }
    if inner.tab_owners.contains_key(&tab.id) {
        return true;
    }
    inner
        .tab_grants
        .iter()
        .any(|grant| grant.tab_id.as_str() == tab.id.as_str())
}

fn tab_shared_member_ids(inner: &Inner, tab_id: &str) -> Vec<String> {
    let mut members: Vec<String> = inner
        .tab_grants
        .iter()
        .filter(|grant| grant.tab_id.as_str() == tab_id)
        .map(|grant| grant.member_id.clone())
        .collect();
    members.sort();
    members.dedup();
    members
}

/// Releases a person's hold on a tab that is no longer an agent tab (after revoking its last share
/// or ending its owner session), so the hold never stays stuck with nobody able to give it back.
fn release_stuck_holder(inner: &mut Inner, tab_id: &str) -> Option<PageId> {
    let page = inner.registry.page_for_tab(tab_id)?;
    if !inner.pages.contains_key(&page) {
        return None;
    }
    let still_agent = {
        let tab = inner.registry.tab(tab_id)?;
        let instance = inner.registry.instance(&tab.instance_id)?;
        tab_agent_page(inner, tab, instance, Some(page))
    };
    if still_agent {
        return None;
    }
    let entry = inner.pages.get_mut(&page)?;
    if entry.control.holder() != Holder::Person {
        return None;
    }
    entry.control.give_back();
    let _ = entry.control.take_returned();
    Some(page)
}

fn tab_info_of(
    inner: &Inner,
    tab: &BrowserTabRow,
    instance: &BrowserInstanceRow,
) -> BrowserTabInfo {
    let page = inner
        .registry
        .page_for_tab(&tab.id)
        .filter(|page| inner.pages.contains_key(page));
    BrowserTabInfo {
        id: tab.id.clone(),
        instance_id: tab.instance_id.clone(),
        position: tab.position,
        title: tab.title.clone(),
        url: tab.url.clone(),
        page,
        selected: instance.selected_tab_id.as_deref() == Some(tab.id.as_str()),
        agent_page: tab_agent_page(inner, tab, instance, page),
        created_at: tab.created_at,
        updated_at: tab.updated_at,
    }
}

fn instance_info_of(inner: &Inner, instance: &BrowserInstanceRow) -> BrowserInstanceInfo {
    let tabs = inner
        .registry
        .tabs_of(&instance.id)
        .into_iter()
        .map(|tab| tab_info_of(inner, tab, instance))
        .collect();
    BrowserInstanceInfo {
        id: instance.id.clone(),
        owner: instance.owner.clone(),
        title: instance.title.clone(),
        profile_id: instance.profile_id.clone(),
        selected_tab_id: instance.selected_tab_id.clone(),
        agent_tab_id: if instance.owner.is_personal() {
            None
        } else {
            instance.agent_tab_id.clone()
        },
        tabs,
        created_at: instance.created_at,
        updated_at: instance.updated_at,
    }
}

fn instance_infos_of(inner: &Inner) -> Vec<BrowserInstanceInfo> {
    inner
        .registry
        .instances()
        .into_iter()
        .map(|instance| instance_info_of(inner, instance))
        .collect()
}

fn find_instance_info<'a>(
    inner: &'a Inner,
    instance_id: &str,
) -> Result<&'a BrowserInstanceRow, BrowserError> {
    inner
        .registry
        .instance(instance_id)
        .ok_or_else(|| BrowserError::InstanceNotFound(instance_id.to_owned()))
}

fn tab_state_of(
    inner: &Inner,
    tab: &BrowserTabRow,
    instance: &BrowserInstanceRow,
) -> BrowserTabState {
    let page = inner
        .registry
        .page_for_tab(&tab.id)
        .filter(|page| inner.pages.contains_key(page));
    if let Some(page) = page
        && let Some(entry) = inner.pages.get(&page)
    {
        let url = if entry.content.url.is_empty() {
            tab.url.clone()
        } else {
            entry.content.url.clone()
        };
        let title = if entry.content.title.is_empty() {
            tab.title.clone()
        } else {
            entry.content.title.clone()
        };
        return BrowserTabState {
            tab_id: tab.id.clone(),
            instance_id: tab.instance_id.clone(),
            owner: instance.owner.clone(),
            page: Some(page),
            url,
            title,
            loading: entry.content.loading,
            can_go_back: entry.content.can_go_back,
            can_go_forward: entry.content.can_go_forward,
            error: entry.content.error.clone(),
            detached: entry.detached,
            agent: entry.agent.clone(),
            holder: Some(entry.control.holder()),
            agent_reads_page: !instance.owner.is_personal() && !entry.control.hides_values(),
            agent_page: tab_agent_page(inner, tab, instance, Some(page)),
            open: entry.created,
            zoom_percent: entry.zoom_percent,
            muted: entry.muted,
            viewport: entry.viewport,
            owner_session_id: inner.tab_owners.get(&tab.id).cloned(),
            shared_member_ids: tab_shared_member_ids(inner, &tab.id),
        };
    }
    BrowserTabState {
        tab_id: tab.id.clone(),
        instance_id: tab.instance_id.clone(),
        owner: instance.owner.clone(),
        page: None,
        url: tab.url.clone(),
        title: tab.title.clone(),
        loading: false,
        can_go_back: false,
        can_go_forward: false,
        error: None,
        detached: false,
        agent: None,
        holder: None,
        agent_reads_page: !instance.owner.is_personal(),
        agent_page: tab_agent_page(inner, tab, instance, None),
        open: false,
        zoom_percent: 100.0,
        muted: false,
        viewport: None,
        owner_session_id: inner.tab_owners.get(&tab.id).cloned(),
        shared_member_ids: tab_shared_member_ids(inner, &tab.id),
    }
}

fn registry_tab_state(inner: &Inner, tab_id: &str) -> Option<BrowserTabState> {
    let tab = inner.registry.tab(tab_id)?;
    let instance = inner.registry.instance(&tab.instance_id)?;
    Some(tab_state_of(inner, tab, instance))
}

/// What the page answered to a DevTools call: its result, or the message of its error.
type CdpAnswer = Result<Value, String>;

/// What a copy would take: the selection of the focused field or of the document, also inside
/// frames of the same site. Password fields give nothing, as in any browser.
const SELECTED_TEXT: &str = "(function read(view) { let node = view.document.activeElement; \
    while (node && node.shadowRoot && node.shadowRoot.activeElement) node = node.shadowRoot.activeElement; \
    if (node && node.tagName === 'IFRAME') { try { return read(node.contentWindow); } catch (error) { return ''; } } \
    if (node && typeof node.selectionStart === 'number') { if (node.type === 'password') return ''; \
    return node.value.slice(node.selectionStart, node.selectionEnd); } \
    return String(view.getSelection()); })(window)";

/// Runs a host bot's read of a connected account.
pub type HostConnectors = Box<dyn Fn(&str, HostTool) -> Value + Send + Sync>;

pub struct BrowserService {
    lynx_home: PathBuf,
    events: Arc<dyn BrowserEvents>,
    frames: Arc<dyn FrameSink>,
    database: Option<Arc<AppDatabase>>,
    inner: Mutex<Inner>,
    /// Starting the engine takes a while and the lock is released meanwhile; this keeps two
    /// callers from starting two engines.
    starting: Mutex<()>,
    /// One closed-tab reopen at a time, so a failed reopen restores its stack entry exactly once.
    reopening: Mutex<()>,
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
    /// Says which worktrees are on a host, whose browser is there too.
    remotes: OnceLock<Arc<dyn RemoteEngines>>,
    /// What runs the tools agents on a host call, and where their sessions are named.
    host_tools: OnceLock<(Arc<dyn ToolHandler>, SessionOwners)>,
    host_connectors: OnceLock<HostConnectors>,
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
            database: None,
            inner: Mutex::new(Inner {
                link: Some(Arc::default()),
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
                registry: BrowserRegistry::default(),
                published_registry: Vec::new(),
                published_tab_states: HashMap::new(),
                closed_tabs: HashMap::new(),
                session_tabs: HashMap::new(),
                session_instances: HashMap::new(),
                tab_owners: HashMap::new(),
                tab_grants: Vec::new(),
            }),
            starting: Mutex::new(()),
            reopening: Mutex::new(()),
            state_changed: Condvar::new(),
            stopping: AtomicBool::new(false),
            cdp_waiting: Mutex::new(HashMap::new()),
            next_cdp_id: AtomicU32::new(1),
            installing: EngineInstallLock::default(),
            run: new_run_id(),
            remotes: OnceLock::new(),
            host_tools: OnceLock::new(),
            host_connectors: OnceLock::new(),
        }
    }

    /// Attaches the app database and loads the persisted logical registry without restoring any
    /// live page. Tabs stay lazily restorable until a person opens them.
    pub fn with_registry_database(
        mut self,
        database: Arc<AppDatabase>,
    ) -> Result<Self, crate::persistence::DatabaseError> {
        let (instances, tabs) = database.load_browser_registry()?;
        {
            let mut inner = self.lock();
            inner.registry = BrowserRegistry::load(instances, tabs);
        }
        self.database = Some(database);
        Ok(self)
    }

    fn persist_registry(&self, registry: &BrowserRegistry) -> Result<(), BrowserError> {
        let Some(database) = &self.database else {
            return Ok(());
        };
        let (instances, tabs) = registry.rows();
        database
            .replace_browser_registry(&instances, &tabs)
            .map_err(|error| BrowserError::RegistryStorage(error.to_string()))
    }

    fn persist_registry_or_log(&self, registry: &BrowserRegistry) {
        if let Err(error) = self.persist_registry(registry) {
            log::error!("{error}");
        }
    }

    fn persist_tab_page_update(&self, tab: &BrowserTabRow) -> Result<(), BrowserError> {
        let Some(database) = &self.database else {
            return Ok(());
        };
        database
            .update_browser_tab_page(tab)
            .map_err(|error| BrowserError::RegistryStorage(error.to_string()))
    }

    fn commit_registry(
        &self,
        inner: &mut Inner,
        next: BrowserRegistry,
    ) -> Result<(), BrowserError> {
        self.persist_registry(&next)?;
        inner.registry = next;
        Ok(())
    }

    fn commit_registry_or_log(&self, inner: &mut Inner, next: BrowserRegistry) {
        self.persist_registry_or_log(&next);
        inner.registry = next;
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

    /// The app's Lynx home, for modules that need to confine files under it.
    pub(crate) fn lynx_home(&self) -> &std::path::Path {
        &self.lynx_home
    }

    /// The canonical root of a workspace-owned page's worktree, for confining a file transfer.
    /// Personal and bot pages have no project root, and a path that is not an existing directory
    /// is refused.
    pub(crate) fn workspace_root_of(
        &self,
        owner: &PageOwner,
    ) -> Result<std::path::PathBuf, BrowserError> {
        let PageOwner::Workspace { worktree_path } = owner else {
            return Err(BrowserError::Page(
                "this page's owner has no project worktree".to_owned(),
            ));
        };
        let root = std::fs::canonicalize(worktree_path)
            .map_err(|_| BrowserError::Page("the page's worktree is not available".to_owned()))?;
        if !root.is_dir() {
            return Err(BrowserError::Page(
                "the page's worktree is not a directory".to_owned(),
            ));
        }
        Ok(root)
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
        if !inner.link.as_ref().is_some_and(|link| link.local_alive()) {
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
        self.publish_registry(inner);
        self.state_changed.notify_all();
    }

    /// Tells the interface about changed logical instances and per-tab states, and only then.
    fn publish_registry(&self, inner: &mut Inner) {
        let instances = instance_infos_of(inner);
        let changed_instances = instances != inner.published_registry;
        if changed_instances {
            inner.published_registry = instances.clone();
        }
        let mut tab_ids = Vec::new();
        for instance in inner.registry.instances() {
            tab_ids.extend(inner.registry.tab_ids_of(&instance.id));
        }
        let mut states = Vec::new();
        for tab_id in tab_ids {
            if let Some(state) = registry_tab_state(inner, &tab_id) {
                states.push(state);
            }
        }
        let current: HashSet<String> = states.iter().map(|state| state.tab_id.clone()).collect();
        let mut changed_states = Vec::new();
        for state in states {
            if inner.published_tab_states.get(&state.tab_id) != Some(&state) {
                inner
                    .published_tab_states
                    .insert(state.tab_id.clone(), state.clone());
                changed_states.push(state);
            }
        }
        inner
            .published_tab_states
            .retain(|tab_id, _| current.contains(tab_id));
        if changed_instances {
            self.events.registry_changed(&instances);
        }
        for state in changed_states {
            self.events.tab_state_changed(&state);
        }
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
        let router = inner.link.clone().ok_or(BrowserError::NotRunning)?;
        if router.local_alive() {
            return Ok(());
        }
        let host = locate(&self.lynx_home)
            .inspect_err(|error| self.fail_engine(&mut inner, error.to_string()))?;

        self.stopping.store(false, Ordering::Release);
        inner.engine = BrowserStatus::Starting;
        inner.engine_error = None;
        self.publish(&mut inner);

        let service = Arc::downgrade(self);
        let cache_root = if self.lynx_home.is_absolute() {
            self.lynx_home.join("browser-profiles")
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(&self.lynx_home).join("browser-profiles"))
                .unwrap_or_else(|_| self.lynx_home.join("browser-profiles"))
        };
        // Starting the host takes a moment; do not hold the lock while it connects.
        drop(inner);
        let link = HostLink::spawn_with_cache(&host, &cache_root, move |event| {
            if let Some(service) = service.upgrade() {
                service.on_link_event(event);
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
        router.set_local(Some(link));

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
            router.set_local(None);
            self.fail_engine(&mut inner, message.clone());
            return Err(BrowserError::EngineFailed(message));
        }
        Ok(())
    }

    pub fn set_remote_engines(&self, remotes: Arc<dyn RemoteEngines>) {
        let _ = self.remotes.set(remotes);
    }

    /// The browser link of the host an owner's worktree is on; None on this computer.
    pub(crate) fn host_of(
        self: &Arc<Self>,
        owner: &PageOwner,
    ) -> Result<Option<(Arc<RemoteLink>, String)>, BrowserError> {
        let Some(remotes) = self.remotes.get() else {
            return Ok(None);
        };
        let engine = match owner {
            PageOwner::Workspace { worktree_path } => remotes.resolve(worktree_path),
            // `<bot>@<host>` is a bot that lives there.
            PageOwner::Bot { id } => match id.split_once('@') {
                Some((_, host)) => remotes.host(host),
                None => return Ok(None),
            },
            PageOwner::Personal => return Ok(None),
        };
        let Some(engine) = engine.map_err(BrowserError::Remote)? else {
            return Ok(None);
        };
        let link = self.attach_host(engine.host_id, engine.host_name, engine.endpoint)?;
        Ok(Some((link, engine.path)))
    }

    /// The browser line to a host. It follows the host's connection, so agents there can ask for
    /// tools with no tab open here.
    pub(crate) fn attach_host(
        self: &Arc<Self>,
        host_id: String,
        host_name: String,
        endpoint: Arc<Endpoint>,
    ) -> Result<Arc<RemoteLink>, BrowserError> {
        let router = self.lock().link.clone().ok_or(BrowserError::NotRunning)?;
        let service = Arc::downgrade(self);
        let host = host_id.clone();
        Ok(router.host(&host_id, || {
            RemoteLink::start(
                host_name,
                endpoint,
                Box::new(move |event| {
                    let service = service.upgrade()?;
                    match event {
                        RemoteEvent::Engine(message) => {
                            service.on_link_event(LinkEvent::Message(message));
                        }
                        RemoteEvent::Progress(progress) => {
                            service.events.engine_progress(progress);
                        }
                        RemoteEvent::Tool(tool) => return Some(service.host_tool(&host, *tool)),
                    }
                    None
                }),
            )
        }))
    }

    /// Who answers a host's bot that reads the person's connected accounts.
    pub fn set_host_connectors(&self, connectors: HostConnectors) {
        let _ = self.host_connectors.set(connectors);
    }

    pub fn set_host_tools(&self, tools: Arc<dyn ToolHandler>, owners: SessionOwners) {
        let _ = self.host_tools.set((tools, owners));
    }

    /// Runs a `browser_*` tool for an agent on a host, on the pages of its worktree.
    fn host_tool(&self, host_id: &str, tool: HostTool) -> Value {
        let refuse =
            |text: &str| json!({ "isError": true, "content": [{ "type": "text", "text": text }] });
        if lynx_core::bots::connector_tools::handles(&tool.name)
            || tool.name == lynx_core::bots::bot_github_review::TOOL
            || tool.name.starts_with("bot_trigger_")
        {
            return match self.host_connectors.get() {
                Some(connectors) => connectors(host_id, tool),
                None => refuse("Connected accounts are unavailable."),
            };
        }
        if !tool.name.starts_with("browser_") {
            return refuse("Only the browser_* tools run on the desktop.");
        }
        let owner = host_owner(host_id, &tool.session).or_else(|| {
            let remotes = self.remotes.get()?;
            let worktree_path = remotes.worktree_key(host_id, &tool.worktree)?;
            Some(PageOwner::Workspace { worktree_path })
        });
        let (Some(owner), Some((tools, owners))) = (owner, self.host_tools.get()) else {
            return refuse("Open this worktree in Lynx on your computer to use its browser.");
        };
        let session = match (&owner, tool.session.parse::<SessionKey>()) {
            // A host's bot takes its thread's tab route, pause included; `@<host>` is never local.
            (PageOwner::Bot { id }, Ok(SessionKey::Thread { thread, .. })) => {
                SessionKey::thread(id, &thread).to_string()
            }
            // The host names its sessions; the prefix keeps one from passing as a local one.
            _ => format!("host:{host_id}:{}", tool.session),
        };
        owners.set(&session, owner);
        tools.call(&session, &tool.agent, &tool.name, tool.arguments)
    }

    /// Starts the engine the owner's pages run on: the host's for a worktree there, else this
    /// computer's. Blocks, so call it off the async runtime.
    pub fn ensure_engine_for(
        self: &Arc<Self>,
        owner: &PageOwner,
    ) -> Result<Option<Arc<RemoteLink>>, BrowserError> {
        match self.host_of(owner)? {
            Some((link, _)) => {
                link.ensure().map_err(BrowserError::Remote)?;
                Ok(Some(link))
            }
            None => {
                self.ensure_running()?;
                Ok(None)
            }
        }
    }

    /// The host link of a page that is there.
    pub(crate) fn remote_page(&self, page: PageId) -> Option<Arc<RemoteLink>> {
        self.lock().link.as_ref()?.remote(page)
    }

    /// The page an owner's agents use, made the first time an agent needs one. Blocks until the
    /// engine has made it, so call it off the async runtime.
    pub fn page_for(self: &Arc<Self>, owner: &PageOwner) -> Result<PageId, BrowserError> {
        if owner.is_personal() {
            return Err(BrowserError::PersonalPagePrivate);
        }
        self.ensure_engine_for(owner)?;
        self.make_page(owner.clone(), true, None)
    }

    /// A new page for an owner, shown to the person and navigated to `url` when given. Blocks
    /// until the engine has made it, so call it off the async runtime.
    pub fn new_page(
        self: &Arc<Self>,
        owner: PageOwner,
        url: Option<&str>,
    ) -> Result<BrowserPageInfo, BrowserError> {
        let address = url.map(normalize).transpose()?;
        self.ensure_engine_for(&owner)?;
        let page = self.make_page(owner, false, address.as_deref())?;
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
        self.ensure_engine_for(&owner)?;
        let page = self.make_page(owner, false, Some(&address))?;
        if let Err(error) = self.send(page, PageCommand::Navigate { url: address }) {
            let _ = self.close_page(page);
            return Err(error);
        }
        self.page_info(page).ok_or(BrowserError::NotRunning)
    }

    /// Everything the persistent registry knows, instances and per-tab states.
    pub fn registry_snapshot(&self) -> BrowserRegistrySnapshot {
        let inner = self.lock();
        let instances = instance_infos_of(&inner);
        let mut tab_ids = Vec::new();
        for instance in inner.registry.instances() {
            tab_ids.extend(inner.registry.tab_ids_of(&instance.id));
        }
        let tabs = tab_ids
            .into_iter()
            .filter_map(|tab_id| registry_tab_state(&inner, &tab_id))
            .collect();
        BrowserRegistrySnapshot { instances, tabs }
    }

    pub fn instance_list(&self) -> Vec<BrowserInstanceInfo> {
        instance_infos_of(&self.lock())
    }

    pub fn instance_get(&self, instance_id: &str) -> Result<BrowserInstanceInfo, BrowserError> {
        let inner = self.lock();
        let instance = find_instance_info(&inner, instance_id)?;
        Ok(instance_info_of(&inner, instance))
    }

    pub fn tab_list(&self, instance_id: &str) -> Result<Vec<BrowserTabInfo>, BrowserError> {
        let inner = self.lock();
        let instance = find_instance_info(&inner, instance_id)?;
        Ok(inner
            .registry
            .tabs_of(instance_id)
            .into_iter()
            .map(|tab| tab_info_of(&inner, tab, instance))
            .collect())
    }

    pub fn tab_get(&self, tab_id: &str) -> Result<BrowserTabInfo, BrowserError> {
        let inner = self.lock();
        let tab = inner
            .registry
            .tab(tab_id)
            .ok_or_else(|| BrowserError::TabNotFound(tab_id.to_owned()))?;
        let instance = find_instance_info(&inner, &tab.instance_id)?;
        Ok(tab_info_of(&inner, tab, instance))
    }

    pub fn tab_state(&self, tab_id: &str) -> Result<BrowserTabState, BrowserError> {
        let inner = self.lock();
        registry_tab_state(&inner, tab_id)
            .ok_or_else(|| BrowserError::TabNotFound(tab_id.to_owned()))
    }

    fn history_key_for_instance(&self, instance_id: &str) -> Result<Option<String>, BrowserError> {
        let inner = self.lock();
        let instance = inner
            .registry
            .instance(instance_id)
            .ok_or_else(|| BrowserError::InstanceNotFound(instance_id.to_owned()))?;
        if instance.profile_id == TEMPORARY_PROFILE_ID {
            return Ok(None);
        }
        let key = profile_key_for(&instance.owner, &instance.profile_id);
        if !valid_history_profile_key(&key) {
            return Err(BrowserError::HistoryStorage(
                "invalid browser profile key".to_owned(),
            ));
        }
        Ok(Some(key))
    }

    pub fn history_list(
        &self,
        instance_id: &str,
        query: &str,
        limit: u32,
    ) -> Result<Vec<BrowserHistoryEntry>, BrowserError> {
        let Some(profile_key) = self.history_key_for_instance(instance_id)? else {
            return Ok(Vec::new());
        };
        let Some(database) = &self.database else {
            return Ok(Vec::new());
        };
        database
            .list_browser_history(&profile_key, query, limit)
            .map_err(|error| BrowserError::HistoryStorage(error.to_string()))
    }

    pub fn history_delete(&self, instance_id: &str, url: &str) -> Result<(), BrowserError> {
        let Some(profile_key) = self.history_key_for_instance(instance_id)? else {
            return Ok(());
        };
        let url = history_address(url).ok_or(BrowserError::InvalidAddress)?;
        let Some(database) = &self.database else {
            return Ok(());
        };
        database
            .delete_browser_history(&profile_key, &url)
            .map_err(|error| BrowserError::HistoryStorage(error.to_string()))
    }

    pub fn history_clear(&self, instance_id: &str) -> Result<(), BrowserError> {
        let Some(profile_key) = self.history_key_for_instance(instance_id)? else {
            return Ok(());
        };
        let Some(database) = &self.database else {
            return Ok(());
        };
        database
            .clear_browser_history(&profile_key)
            .map_err(|error| BrowserError::HistoryStorage(error.to_string()))
    }

    fn record_history_visit(&self, profile_key: &str, url: &str) {
        let Some(database) = &self.database else {
            return;
        };
        if let Err(error) = database.record_browser_history(profile_key, url, "", now_secs()) {
            log::error!("{error}");
        }
    }

    fn record_history_title(&self, profile_key: &str, url: &str, title: &str) {
        let Some(database) = &self.database else {
            return;
        };
        if let Err(error) = database.update_browser_history_title(profile_key, url, title) {
            log::error!("{error}");
        }
    }

    pub fn create_instance(
        &self,
        owner: PageOwner,
        title: Option<String>,
        profile_id: Option<String>,
        url: Option<String>,
    ) -> Result<BrowserInstanceInfo, BrowserError> {
        validate_owner(&owner)?;
        let address = url.map(|url| normalize(&url)).transpose()?;
        let now = now_secs();
        let mut inner = self.lock();
        let mut next = inner.registry.clone();
        let instance = next.create_instance(owner, title, profile_id, now)?;
        next.insert_tab(&instance.id, address.unwrap_or_default(), None, None, now)?;
        self.commit_registry(&mut inner, next)?;
        self.publish(&mut inner);
        let instance = find_instance_info(&inner, &instance.id)?;
        Ok(instance_info_of(&inner, instance))
    }

    pub fn rename_instance(
        &self,
        instance_id: &str,
        title: &str,
    ) -> Result<BrowserInstanceInfo, BrowserError> {
        let mut inner = self.lock();
        let mut next = inner.registry.clone();
        next.rename_instance(instance_id, title, now_secs())?;
        self.commit_registry(&mut inner, next)?;
        self.publish(&mut inner);
        let instance = find_instance_info(&inner, instance_id)?;
        Ok(instance_info_of(&inner, instance))
    }

    pub fn delete_instance(&self, instance_id: &str) -> Result<(), BrowserError> {
        let (link, pages) = {
            let mut inner = self.lock();
            if inner.registry.instance(instance_id).is_none() {
                return Err(BrowserError::InstanceNotFound(instance_id.to_owned()));
            }
            let pages: Vec<PageId> = inner
                .registry
                .tabs_of(instance_id)
                .into_iter()
                .filter_map(|tab| inner.registry.page_for_tab(&tab.id))
                .collect();
            let tab_ids: Vec<String> = inner
                .registry
                .tabs_of(instance_id)
                .into_iter()
                .map(|tab| tab.id.clone())
                .collect();
            let mut next = inner.registry.clone();
            next.remove_instance(instance_id)
                .ok_or_else(|| BrowserError::InstanceNotFound(instance_id.to_owned()))?;
            self.commit_registry(&mut inner, next)?;
            inner.closed_tabs.remove(instance_id);
            for page in &pages {
                inner.pages.remove(page);
                inner.agent_pages.retain(|_, owned| owned != page);
                if inner.shown == Some(*page) {
                    inner.shown = None;
                }
            }
            inner.session_instances.retain(|_, owned| {
                owned.remove(instance_id);
                !owned.is_empty()
            });
            inner
                .session_tabs
                .retain(|_, linked| !tab_ids.iter().any(|id| id == linked.as_str()));
            inner
                .tab_grants
                .retain(|grant| !tab_ids.iter().any(|id| id == grant.tab_id.as_str()));
            for tab_id in &tab_ids {
                inner.tab_owners.remove(tab_id);
            }
            self.publish(&mut inner);
            (inner.link.clone(), pages)
        };
        for page in pages {
            surface::forget(page);
            if let Some(link) = &link {
                let _ = link.send(&ToHost::ClosePage { page });
            }
        }
        Ok(())
    }

    /// Closes one agent session's browser only when it owns the instance and every tab in it, and
    /// no tab is held or private under the person. Checks and mutation share one lock, so a refusal
    /// leaves every tab where it was.
    pub fn close_agent_instance(
        &self,
        session: &str,
        owner: &PageOwner,
        instance_id: &str,
    ) -> Result<(), BrowserError> {
        let (link, pages) = {
            let mut inner = self.lock();
            let instance = inner
                .registry
                .instance(instance_id)
                .cloned()
                .ok_or_else(|| BrowserError::InstanceNotFound(instance_id.to_owned()))?;
            if &instance.owner != owner || instance.owner.is_personal() {
                return Err(BrowserError::Page(
                    "that browser belongs to another owner".to_owned(),
                ));
            }
            if inner
                .session_instances
                .get(session)
                .is_none_or(|owned| !owned.contains(instance_id))
            {
                return Err(BrowserError::Page(
                    "this session can only close the browser it created".to_owned(),
                ));
            }
            let tab_ids: Vec<String> = inner
                .registry
                .tabs_of(instance_id)
                .into_iter()
                .map(|tab| tab.id.clone())
                .collect();
            for tab_id in &tab_ids {
                if inner.tab_owners.get(tab_id).map(String::as_str) != Some(session) {
                    return Err(BrowserError::Page(
                        "this browser has tabs that belong to someone else".to_owned(),
                    ));
                }
                if inner
                    .registry
                    .page_for_tab(tab_id)
                    .and_then(|page| inner.pages.get(&page))
                    .is_some_and(|entry| {
                        entry.control.holder() == Holder::Person || entry.control.hides_values()
                    })
                {
                    return Err(BrowserError::Page(
                        "the person is using a tab of this browser; it cannot be closed now"
                            .to_owned(),
                    ));
                }
            }
            let pages: Vec<PageId> = tab_ids
                .iter()
                .filter_map(|tab_id| inner.registry.page_for_tab(tab_id))
                .collect();
            let mut next = inner.registry.clone();
            next.remove_instance(instance_id)
                .ok_or_else(|| BrowserError::InstanceNotFound(instance_id.to_owned()))?;
            self.commit_registry(&mut inner, next)?;
            inner.closed_tabs.remove(instance_id);
            for page in &pages {
                inner.pages.remove(page);
                inner.agent_pages.retain(|_, owned| owned != page);
                if inner.shown == Some(*page) {
                    inner.shown = None;
                }
            }
            for owned in inner.session_instances.values_mut() {
                owned.remove(instance_id);
            }
            inner.session_instances.retain(|_, owned| !owned.is_empty());
            inner
                .session_tabs
                .retain(|_, linked| !tab_ids.iter().any(|id| id == linked.as_str()));
            inner
                .tab_grants
                .retain(|grant| !tab_ids.iter().any(|id| id == grant.tab_id.as_str()));
            for tab_id in &tab_ids {
                inner.tab_owners.remove(tab_id);
            }
            self.publish(&mut inner);
            (inner.link.clone(), pages)
        };
        for page in pages {
            surface::forget(page);
            if let Some(link) = &link {
                let _ = link.send(&ToHost::ClosePage { page });
            }
        }
        Ok(())
    }

    /// Closes one tab only when this session created it and the person is not holding it. Under
    /// one lock, a refusal changes nothing.
    pub fn close_agent_tab(
        &self,
        session: &str,
        owner: &PageOwner,
        tab_id: &str,
    ) -> Result<(), BrowserError> {
        let (link, page) = {
            let mut inner = self.lock();
            let instance_id = inner
                .registry
                .tab(tab_id)
                .map(|tab| tab.instance_id.clone())
                .ok_or_else(|| BrowserError::TabNotFound(tab_id.to_owned()))?;
            let instance = inner
                .registry
                .instance(&instance_id)
                .cloned()
                .ok_or_else(|| BrowserError::InstanceNotFound(instance_id.clone()))?;
            if &instance.owner != owner || instance.owner.is_personal() {
                return Err(BrowserError::Page(
                    "that tab belongs to another owner".to_owned(),
                ));
            }
            if inner.tab_owners.get(tab_id).map(String::as_str) != Some(session) {
                return Err(BrowserError::Page(
                    "this session can only close tabs it created".to_owned(),
                ));
            }
            if inner
                .registry
                .page_for_tab(tab_id)
                .and_then(|page| inner.pages.get(&page))
                .is_some_and(|entry| {
                    entry.control.holder() == Holder::Person || entry.control.hides_values()
                })
            {
                return Err(BrowserError::Page(
                    "the person is using that tab; it cannot be closed now".to_owned(),
                ));
            }
            let profile_id = instance.profile_id.clone();
            let page = inner.registry.page_for_tab(tab_id);
            let mut next = inner.registry.clone();
            let removed = next
                .remove_tab(tab_id, now_secs())
                .ok_or_else(|| BrowserError::TabNotFound(tab_id.to_owned()))?;
            self.commit_registry(&mut inner, next)?;
            remember_closed_tab(
                &mut inner,
                &instance_id,
                ClosedTab {
                    url: persisted_address(&removed.url),
                    title: removed.title,
                    profile_id,
                },
            );
            if let Some(page) = page {
                inner.pages.remove(&page);
                inner.agent_pages.retain(|_, owned| *owned != page);
                if inner.shown == Some(page) {
                    inner.shown = None;
                }
            }
            inner
                .session_tabs
                .retain(|_, linked| linked.as_str() != tab_id);
            inner
                .tab_grants
                .retain(|grant| grant.tab_id.as_str() != tab_id);
            inner.tab_owners.remove(tab_id);
            self.publish(&mut inner);
            (inner.link.clone(), page)
        };
        if let Some(page) = page {
            surface::forget(page);
            if let Some(link) = &link {
                let _ = link.send(&ToHost::ClosePage { page });
            }
        }
        Ok(())
    }

    pub fn duplicate_instance(
        &self,
        instance_id: &str,
    ) -> Result<BrowserInstanceInfo, BrowserError> {
        let mut inner = self.lock();
        let mut next = inner.registry.clone();
        let duplicate = next.duplicate_instance(instance_id, now_secs())?;
        self.commit_registry(&mut inner, next)?;
        self.publish(&mut inner);
        let instance = find_instance_info(&inner, &duplicate.id)?;
        Ok(instance_info_of(&inner, instance))
    }

    pub fn create_tab(
        self: &Arc<Self>,
        instance_id: &str,
        url: Option<String>,
        activate: bool,
    ) -> Result<BrowserTabInfo, BrowserError> {
        let address = url.map(|url| normalize(&url)).transpose()?;
        let tab_id = {
            let mut inner = self.lock();
            find_instance_info(&inner, instance_id)?;
            let now = now_secs();
            let mut next = inner.registry.clone();
            let tab = next.insert_tab(instance_id, address.unwrap_or_default(), None, None, now)?;
            next.select_tab(instance_id, Some(&tab.id), now)?;
            self.commit_registry(&mut inner, next)?;
            self.publish(&mut inner);
            tab.id
        };
        if activate {
            self.open_tab(&tab_id, false)?;
        }
        self.tab_get(&tab_id)
    }

    pub fn rename_tab(&self, tab_id: &str, title: &str) -> Result<BrowserTabInfo, BrowserError> {
        let mut inner = self.lock();
        let mut next = inner.registry.clone();
        next.rename_tab(tab_id, title, now_secs())?;
        self.commit_registry(&mut inner, next)?;
        self.publish(&mut inner);
        let tab = inner
            .registry
            .tab(tab_id)
            .ok_or_else(|| BrowserError::TabNotFound(tab_id.to_owned()))?;
        let instance = find_instance_info(&inner, &tab.instance_id)?;
        Ok(tab_info_of(&inner, tab, instance))
    }

    pub fn delete_tab(&self, tab_id: &str) -> Result<(), BrowserError> {
        let (link, page) = {
            let mut inner = self.lock();
            let instance_id = inner
                .registry
                .tab(tab_id)
                .map(|tab| tab.instance_id.clone())
                .ok_or_else(|| BrowserError::TabNotFound(tab_id.to_owned()))?;
            let profile_id = inner
                .registry
                .instance(&instance_id)
                .map(|instance| instance.profile_id.clone())
                .ok_or_else(|| BrowserError::InstanceNotFound(instance_id.clone()))?;
            let page = inner.registry.page_for_tab(tab_id);
            let mut next = inner.registry.clone();
            let removed = next
                .remove_tab(tab_id, now_secs())
                .ok_or_else(|| BrowserError::TabNotFound(tab_id.to_owned()))?;
            self.commit_registry(&mut inner, next)?;
            remember_closed_tab(
                &mut inner,
                &instance_id,
                ClosedTab {
                    url: persisted_address(&removed.url),
                    title: removed.title,
                    profile_id,
                },
            );
            if let Some(page) = page {
                inner.pages.remove(&page);
                inner.agent_pages.retain(|_, owned| *owned != page);
                if inner.shown == Some(page) {
                    inner.shown = None;
                }
            }
            inner
                .session_tabs
                .retain(|_, linked| linked.as_str() != tab_id);
            inner
                .tab_grants
                .retain(|grant| grant.tab_id.as_str() != tab_id);
            inner.tab_owners.remove(tab_id);
            self.publish(&mut inner);
            (inner.link.clone(), page)
        };
        if let Some(page) = page {
            surface::forget(page);
            if let Some(link) = &link {
                let _ = link.send(&ToHost::ClosePage { page });
            }
        }
        Ok(())
    }

    /// Reopens the most recently closed tab of an instance in its original profile, selected and
    /// with a fresh live page. It is never assigned to an agent or linked to a bot thread.
    pub fn reopen_tab(
        self: &Arc<Self>,
        instance_id: &str,
    ) -> Result<Option<BrowserTabInfo>, BrowserError> {
        let _reopening = self
            .reopening
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (tab_id, previous_selected, closed) = {
            let mut inner = self.lock();
            let profile_id = inner
                .registry
                .instance(instance_id)
                .map(|instance| instance.profile_id.clone())
                .ok_or_else(|| BrowserError::InstanceNotFound(instance_id.to_owned()))?;
            let Some(closed) = inner
                .closed_tabs
                .get_mut(instance_id)
                .and_then(|stack| stack.pop())
            else {
                return Ok(None);
            };
            if closed.profile_id != profile_id {
                restore_closed_tab(&mut inner, instance_id, closed);
                return Err(BrowserError::ProfileMismatch);
            }
            let previous_selected = inner
                .registry
                .instance(instance_id)
                .and_then(|instance| instance.selected_tab_id.clone());
            let now = now_secs();
            let title = (!closed.title.trim().is_empty()).then(|| closed.title.clone());
            let mut next = inner.registry.clone();
            let tab = match next.insert_tab(instance_id, closed.url.clone(), title, None, now) {
                Ok(tab) => tab,
                Err(error) => {
                    restore_closed_tab(&mut inner, instance_id, closed);
                    return Err(error);
                }
            };
            if let Err(error) = next.select_tab(instance_id, Some(&tab.id), now) {
                restore_closed_tab(&mut inner, instance_id, closed);
                return Err(error);
            }
            if let Err(error) = self.commit_registry(&mut inner, next) {
                restore_closed_tab(&mut inner, instance_id, closed);
                return Err(error);
            }
            self.publish(&mut inner);
            (tab.id, previous_selected, closed)
        };
        let opened = self
            .open_tab(&tab_id, false)
            .and_then(|_| self.tab_get(&tab_id));
        match opened {
            Ok(tab) => Ok(Some(tab)),
            Err(error) => {
                self.rollback_reopened_tab(
                    instance_id,
                    &tab_id,
                    previous_selected.as_deref(),
                    &closed,
                );
                Err(error)
            }
        }
    }

    fn rollback_reopened_tab(
        &self,
        instance_id: &str,
        tab_id: &str,
        previous_selected: Option<&str>,
        closed: &ClosedTab,
    ) {
        let (link, page) = {
            let mut inner = self.lock();
            let page = inner.registry.page_for_tab(tab_id);
            let now = now_secs();
            let mut next = inner.registry.clone();
            next.remove_tab(tab_id, now);
            let restore_selection = previous_selected.is_some_and(|previous| {
                next.tab(previous)
                    .is_some_and(|tab| tab.instance_id == instance_id)
            });
            if restore_selection {
                let _ = next.select_tab(instance_id, previous_selected, now);
            }
            if let Err(error) = self.persist_registry(&next) {
                log::error!("{error}");
            }
            inner.registry = next;
            if let Some(page) = page {
                inner.pages.remove(&page);
                inner.agent_pages.retain(|_, owned| *owned != page);
                if inner.shown == Some(page) {
                    inner.shown = None;
                }
            }
            restore_closed_tab(&mut inner, instance_id, closed.clone());
            self.publish(&mut inner);
            (inner.link.clone(), page)
        };
        if let Some(page) = page {
            surface::forget(page);
            if let Some(link) = &link {
                let _ = link.send(&ToHost::ClosePage { page });
            }
        }
    }

    pub fn move_tab(
        &self,
        tab_id: &str,
        target_instance_id: &str,
        position: Option<u32>,
    ) -> Result<BrowserInstanceInfo, BrowserError> {
        let mut inner = self.lock();
        let mut next = inner.registry.clone();
        next.move_tab(
            tab_id,
            target_instance_id,
            position.map(|position| position as usize),
            now_secs(),
        )?;
        self.commit_registry(&mut inner, next)?;
        self.publish(&mut inner);
        let instance = find_instance_info(&inner, target_instance_id)?;
        Ok(instance_info_of(&inner, instance))
    }

    pub fn split_tab(
        &self,
        tab_id: &str,
        title: Option<String>,
        profile_id: Option<String>,
    ) -> Result<BrowserInstanceInfo, BrowserError> {
        let mut inner = self.lock();
        let mut next = inner.registry.clone();
        let instance = next.split_tab(tab_id, title, profile_id, now_secs())?;
        self.commit_registry(&mut inner, next)?;
        self.publish(&mut inner);
        let instance = find_instance_info(&inner, &instance.id)?;
        Ok(instance_info_of(&inner, instance))
    }

    pub fn duplicate_tab(&self, tab_id: &str) -> Result<BrowserTabInfo, BrowserError> {
        let mut inner = self.lock();
        let mut next = inner.registry.clone();
        let duplicate = next.duplicate_tab(tab_id, now_secs())?;
        self.commit_registry(&mut inner, next)?;
        self.publish(&mut inner);
        let tab = inner
            .registry
            .tab(&duplicate.id)
            .ok_or_else(|| BrowserError::TabNotFound(duplicate.id.clone()))?;
        let instance = find_instance_info(&inner, &tab.instance_id)?;
        Ok(tab_info_of(&inner, tab, instance))
    }

    /// Restores one persisted tab lazily: creates a fresh live page for its saved address and
    /// title only. It never restores cookies, inputs, holds, thread links or agent assignment,
    /// and never adds the page to the owner's agent page map.
    fn hydrate_tab(self: &Arc<Self>, tab_id: &str) -> Result<PageId, BrowserError> {
        let existing = {
            let inner = self.lock();
            if inner.registry.tab(tab_id).is_none() {
                return Err(BrowserError::TabNotFound(tab_id.to_owned()));
            }
            inner
                .registry
                .page_for_tab(tab_id)
                .filter(|page| inner.pages.contains_key(page))
        };
        if let Some(page) = existing {
            self.wait_created(page)?;
            return Ok(page);
        }
        let owner = {
            let inner = self.lock();
            let tab = inner
                .registry
                .tab(tab_id)
                .ok_or_else(|| BrowserError::TabNotFound(tab_id.to_owned()))?;
            find_instance_info(&inner, &tab.instance_id)?.owner.clone()
        };
        let host = self.ensure_engine_for(&owner)?;
        let (page, link, url) = {
            let mut inner = self.lock();
            let tab = inner
                .registry
                .tab(tab_id)
                .cloned()
                .ok_or_else(|| BrowserError::TabNotFound(tab_id.to_owned()))?;
            let instance = find_instance_info(&inner, &tab.instance_id)?;
            let owner = instance.owner.clone();
            let profile_id = instance.profile_id.clone();
            if let Some(page) = inner
                .registry
                .page_for_tab(tab_id)
                .filter(|page| inner.pages.contains_key(page))
            {
                drop(inner);
                self.wait_created(page)?;
                return Ok(page);
            }
            let Some(link) = inner.link.clone() else {
                return Err(BrowserError::NotRunning);
            };
            let page = inner.next_page;
            inner.next_page += 1;
            let url = tab.url.clone();
            let mut entry = Page::new_for_profile(owner, Some(tab_id.to_owned()), &profile_id);
            entry.content.url = url.clone();
            entry.content.title = tab.title;
            let create = ToHost::CreatePage {
                page,
                profile_key: entry.profile_key.clone(),
                temporary: entry.temporary,
            };
            inner.pages.insert(page, entry);
            inner.registry.bind_page(tab_id, page);
            if let Some(host) = &host {
                link.route(page, Arc::clone(host), tab_id.to_owned());
            }
            if let Err(error) = link.send(&create) {
                let mut next = inner.registry.clone();
                next.unbind_page(page);
                inner.registry = next;
                inner.pages.remove(&page);
                self.publish(&mut inner);
                drop(inner);
                surface::forget(page);
                return Err(error.into());
            }
            (page, link, url)
        };
        if let Err(error) = self.wait_created(page) {
            self.discard_hydrated_page(page, &link);
            return Err(error);
        }
        if let Err(error) = self.require_hydrated_page(tab_id, page) {
            self.discard_hydrated_page(page, &link);
            return Err(error);
        }
        for method in DIAGNOSTIC_DOMAINS {
            let _ = self.cdp(page, method, Value::Null, DIAGNOSTICS_TIMEOUT);
        }
        // A page the host kept running is where it is; loading it again would lose its state.
        let adopted = host.is_some_and(|host| host.adopted(page));
        if !adopted && !url.is_empty() && url != "about:blank" {
            if let Err(error) = self.require_hydrated_page(tab_id, page) {
                self.discard_hydrated_page(page, &link);
                return Err(error);
            }
            if let Err(error) = self.send(page, PageCommand::Navigate { url }) {
                self.discard_hydrated_page(page, &link);
                return Err(error);
            }
        }
        let mut inner = self.lock();
        self.publish(&mut inner);
        Ok(page)
    }

    fn require_hydrated_page(&self, tab_id: &str, page: PageId) -> Result<(), BrowserError> {
        let inner = self.lock();
        if inner.registry.tab(tab_id).is_none() {
            return Err(BrowserError::TabNotFound(tab_id.to_owned()));
        }
        if !inner.pages.contains_key(&page) {
            return Err(BrowserError::NotRunning);
        }
        Ok(())
    }

    fn discard_hydrated_page(&self, page: PageId, link: &Arc<EngineLink>) {
        self.forget_page(page, false);
        let _ = link.send(&ToHost::ClosePage { page });
    }

    fn select_tab_metadata(&self, tab_id: &str) -> Result<(), BrowserError> {
        let mut inner = self.lock();
        let tab = inner
            .registry
            .tab(tab_id)
            .cloned()
            .ok_or_else(|| BrowserError::TabNotFound(tab_id.to_owned()))?;
        let mut next = inner.registry.clone();
        next.select_tab(&tab.instance_id, Some(tab_id), now_secs())?;
        self.commit_registry(&mut inner, next)?;
        self.publish(&mut inner);
        Ok(())
    }

    /// Opens (or lazily restores) a logical tab. With `show`, it also becomes the page the person sees.
    pub fn open_tab(
        self: &Arc<Self>,
        tab_id: &str,
        show: bool,
    ) -> Result<BrowserTabState, BrowserError> {
        let page = self.hydrate_tab(tab_id)?;
        if show {
            self.show_page(page)?;
        } else {
            self.select_tab_metadata(tab_id)?;
        }
        self.tab_state(tab_id)
    }

    /// Selects an instance (optionally a tab in it), lazily restoring and showing its page.
    pub fn instance_select(
        self: &Arc<Self>,
        instance_id: &str,
        tab_id: Option<&str>,
    ) -> Result<BrowserTabState, BrowserError> {
        let tab_id = {
            let mut inner = self.lock();
            let mut next = inner.registry.clone();
            let tab = next.select_tab(instance_id, tab_id, now_secs())?;
            self.commit_registry(&mut inner, next)?;
            self.publish(&mut inner);
            tab.id
        };
        self.open_tab(&tab_id, true)
    }

    pub fn tab_select(self: &Arc<Self>, tab_id: &str) -> Result<BrowserTabState, BrowserError> {
        let instance_id = {
            let inner = self.lock();
            inner
                .registry
                .tab(tab_id)
                .map(|tab| tab.instance_id.clone())
                .ok_or_else(|| BrowserError::TabNotFound(tab_id.to_owned()))?
        };
        self.instance_select(&instance_id, Some(tab_id))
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
        let Some((owner, tab_id)) = inner
            .pages
            .get(&page)
            .filter(|entry| entry.created)
            .map(|entry| (entry.owner.clone(), entry.tab_id.clone()))
        else {
            return Err(BrowserError::NotRunning);
        };
        if owner.is_personal() {
            return Err(BrowserError::PersonalPagePrivate);
        }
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
        if let Some(tab_id) = tab_id {
            let mut next = inner.registry.clone();
            next.assign_agent_tab(&owner, &tab_id, now_secs())?;
            self.commit_registry(&mut inner, next)?;
        }
        inner.agent_pages.insert(owner, page);
        self.publish(&mut inner);
        Ok(())
    }

    fn prepare_registry_tab(
        &self,
        inner: &mut Inner,
        owner: &PageOwner,
        agent: bool,
        url: Option<&str>,
    ) -> Result<String, BrowserError> {
        let now = now_secs();
        let mut next = inner.registry.clone();
        let instance_id = match next.find_instance_for_owner(owner) {
            Some(instance) => instance.id.clone(),
            None => next.create_instance(owner.clone(), None, None, now)?.id,
        };
        let tab = next.insert_tab(&instance_id, url.unwrap_or("").to_owned(), None, None, now)?;
        if agent {
            next.assign_agent_tab(owner, &tab.id, now)?;
        }
        self.commit_registry(inner, next)?;
        Ok(tab.id)
    }

    /// Makes a page for `owner`, or returns the owner's agent page when `agent` is set and it
    /// exists. The engine must be running.
    fn make_page(
        self: &Arc<Self>,
        owner: PageOwner,
        agent: bool,
        url: Option<&str>,
    ) -> Result<PageId, BrowserError> {
        if agent && owner.is_personal() {
            return Err(BrowserError::PersonalPagePrivate);
        }
        let host = self.host_of(&owner)?;
        let (page, create, tab_id) = {
            let mut inner = self.lock();
            if agent && let Some(existing) = inner.agent_pages.get(&owner).copied() {
                drop(inner);
                self.wait_created(existing)?;
                return Ok(existing);
            }
            let tab_id = self.prepare_registry_tab(&mut inner, &owner, agent, url)?;
            let profile_id = inner
                .registry
                .tab(&tab_id)
                .and_then(|tab| inner.registry.instance(&tab.instance_id))
                .map(|instance| instance.profile_id.clone())
                .unwrap_or_else(|| "default".to_owned());
            let page = inner.next_page;
            inner.next_page += 1;
            let entry = Page::new_for_profile(owner.clone(), Some(tab_id.clone()), &profile_id);
            let create = ToHost::CreatePage {
                page,
                profile_key: entry.profile_key.clone(),
                temporary: entry.temporary,
            };
            inner.pages.insert(page, entry);
            if agent {
                inner.agent_pages.insert(owner, page);
            }
            inner.registry.bind_page(&tab_id, page);
            (page, create, tab_id)
        };
        let Some(link) = self.lock().link.clone() else {
            self.forget_page(page, true);
            return Err(BrowserError::NotRunning);
        };
        if let Some((host, _)) = host {
            link.route(page, host, tab_id);
        }
        if let Err(error) = link.send(&create) {
            self.forget_page(page, true);
            return Err(error.into());
        }
        if let Err(error) = self.wait_created(page) {
            self.forget_page(page, true);
            let _ = link.send(&ToHost::ClosePage { page });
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

    /// Drops a page Lynx has not got from the engine, so the owner can ask for a new one. A tab
    /// that was never restored keeps its logical row when `delete_tab` is false.
    fn forget_page(&self, page: PageId, delete_tab: bool) {
        {
            let mut inner = self.lock();
            let tab_id = inner.registry.tab_id_for_page(page).map(str::to_owned);
            inner.pages.remove(&page);
            inner.agent_pages.retain(|_, owned| *owned != page);
            if inner.shown == Some(page) {
                inner.shown = None;
            }
            if let Some(tab_id) = tab_id {
                if delete_tab {
                    let mut next = inner.registry.clone();
                    next.remove_tab(&tab_id, now_secs());
                    self.commit_registry_or_log(&mut inner, next);
                } else {
                    let mut next = inner.registry.clone();
                    next.unbind_page(page);
                    inner.registry = next;
                }
            }
            self.publish(&mut inner);
        }
        surface::forget(page);
    }

    /// Shows `page` to the person, and hides the page that was shown before.
    pub fn show_page(&self, page: PageId) -> Result<BrowserState, BrowserError> {
        let previous = {
            let mut inner = self.lock();
            if !inner.pages.get(&page).is_some_and(|entry| entry.created) {
                return Err(BrowserError::NotRunning);
            }
            if let Some(tab_id) = inner.registry.tab_id_for_page(page).map(str::to_owned) {
                let instance_id = inner
                    .registry
                    .tab(&tab_id)
                    .map(|tab| tab.instance_id.clone());
                if let Some(instance_id) = instance_id {
                    let mut next = inner.registry.clone();
                    if next
                        .select_tab(&instance_id, Some(&tab_id), now_secs())
                        .is_ok()
                    {
                        self.commit_registry_or_log(&mut inner, next);
                    }
                }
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
        let mut inner = self.lock();
        if !inner.pages.get(&page).is_some_and(|entry| entry.created) {
            return;
        }
        let link = inner.link.clone();
        let visible = wants_visible(&inner, page);
        if let Some(link) = link {
            let _ = link.send(&ToHost::Page {
                page,
                command: PageCommand::Visible { visible },
            });
        }
        sync_frame_rate(&mut inner, page);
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
            let tab_id = inner.registry.tab_id_for_page(page).map(str::to_owned);
            if inner.shown == Some(page) {
                inner.shown = None;
            }
            inner.pages.remove(&page);
            inner.agent_pages.retain(|_, owned| *owned != page);
            if let Some(tab_id) = tab_id {
                let mut next = inner.registry.clone();
                next.remove_tab(&tab_id, now_secs());
                self.commit_registry_or_log(&mut inner, next);
            }
            self.publish(&mut inner);
            link
        };
        surface::forget(page);
        link.send(&ToHost::ClosePage { page })
            .map_err(BrowserError::from)
    }

    /// Starts the engine if needed. When an address is given and a page is shown, that page goes
    /// to it. Blocks for the engine's start-up, so call it off the async runtime.
    pub fn open(self: &Arc<Self>, url: Option<&str>) -> Result<BrowserState, BrowserError> {
        let address = url.map(normalize).transpose()?;
        let shown = self.lock().shown;
        if shown.and_then(|page| self.remote_page(page)).is_none() {
            self.ensure_running()?;
        }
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
        let mut inner = self.lock();
        let page = inner.shown.ok_or(BrowserError::NotRunning)?;
        // The person's own navigation, from the address or the toolbar. Only the person sends these:
        // the agent sends to its own page. What they entered may show in the page's address.
        let touched = typed_by_person(&mut inner, page);
        if touched {
            self.publish(&mut inner);
        }
        drop(inner);
        self.send(page, command)
    }

    /// Sends a person's command to an explicit page, without touching the global shown page.
    /// What the person navigates or reloads keeps the page private from its owner's agent.
    pub fn page_command(&self, page: PageId, command: PageCommand) -> Result<(), BrowserError> {
        let mut inner = self.lock();
        if !inner.pages.contains_key(&page) {
            return Err(BrowserError::NotRunning);
        }
        let touched = typed_by_person(&mut inner, page);
        if touched {
            self.publish(&mut inner);
        }
        drop(inner);
        self.send(page, command)
    }

    /// Navigates one explicit page to what the person typed or opened.
    pub fn navigate_page(&self, page: PageId, input: &str) -> Result<(), BrowserError> {
        let url = normalize(input)?;
        self.page_command(page, PageCommand::Navigate { url })
    }

    /// Finds text on one explicit page. The search term is sent only to the engine and never
    /// stored, persisted or logged.
    pub fn find_page(
        &self,
        page: PageId,
        text: &str,
        forward: bool,
        match_case: bool,
        find_next: bool,
    ) -> Result<(), BrowserError> {
        if text.is_empty() || text.len() > 4096 {
            return Err(BrowserError::InvalidFindText);
        }
        let link = {
            let mut inner = self.lock();
            let link = inner.link.clone().ok_or(BrowserError::NotRunning)?;
            let touched = {
                let entry = inner
                    .pages
                    .get_mut(&page)
                    .filter(|entry| entry.created)
                    .ok_or(BrowserError::NotRunning)?;
                let before = entry.control.hides_values();
                entry.control.typed_by_person();
                !before && entry.control.hides_values()
            };
            if touched {
                self.publish(&mut inner);
            }
            link
        };
        link.send(&ToHost::Page {
            page,
            command: PageCommand::Find {
                text: text.to_owned(),
                forward,
                match_case,
                find_next,
            },
        })
        .map_err(BrowserError::from)
    }

    /// Stops the search on one explicit page and clears its selection.
    pub fn stop_find(&self, page: PageId) -> Result<(), BrowserError> {
        let link = {
            let mut inner = self.lock();
            let link = inner.link.clone().ok_or(BrowserError::NotRunning)?;
            let touched = {
                let entry = inner
                    .pages
                    .get_mut(&page)
                    .filter(|entry| entry.created)
                    .ok_or(BrowserError::NotRunning)?;
                let before = entry.control.hides_values();
                entry.control.typed_by_person();
                !before && entry.control.hides_values()
            };
            if touched {
                self.publish(&mut inner);
            }
            link
        };
        link.send(&ToHost::Page {
            page,
            command: PageCommand::StopFind {
                clear_selection: true,
            },
        })
        .map_err(BrowserError::from)
    }

    /// Sets the zoom percentage of one explicit page (25 to 500). The same command may be sent
    /// again to reapply a tab's zoom after navigating to a fresh origin; events fire only on change.
    pub fn set_zoom(&self, page: PageId, percent: f64) -> Result<(), BrowserError> {
        if !percent.is_finite() || !(25.0..=500.0).contains(&percent) {
            return Err(BrowserError::InvalidZoom);
        }
        let link = {
            let mut inner = self.lock();
            let link = inner.link.clone().ok_or(BrowserError::NotRunning)?;
            let (touched, changed) = {
                let entry = inner
                    .pages
                    .get_mut(&page)
                    .filter(|entry| entry.created)
                    .ok_or(BrowserError::NotRunning)?;
                let before = entry.control.hides_values();
                entry.control.typed_by_person();
                let touched = !before && entry.control.hides_values();
                let changed = entry.zoom_percent != percent;
                if changed {
                    entry.zoom_percent = percent;
                }
                (touched, changed)
            };
            if touched || changed {
                self.publish(&mut inner);
            }
            link
        };
        link.send(&ToHost::Page {
            page,
            command: PageCommand::SetZoom { percent },
        })
        .map_err(BrowserError::from)
    }

    /// Mutes or unmutes one explicit page. Events fire only when the value changes.
    pub fn set_muted(&self, page: PageId, muted: bool) -> Result<(), BrowserError> {
        let link = {
            let mut inner = self.lock();
            let link = inner.link.clone().ok_or(BrowserError::NotRunning)?;
            let (touched, changed) = {
                let entry = inner
                    .pages
                    .get_mut(&page)
                    .filter(|entry| entry.created)
                    .ok_or(BrowserError::NotRunning)?;
                let before = entry.control.hides_values();
                entry.control.typed_by_person();
                let touched = !before && entry.control.hides_values();
                let changed = entry.muted != muted;
                if changed {
                    entry.muted = muted;
                }
                (touched, changed)
            };
            if touched || changed {
                self.publish(&mut inner);
            }
            link
        };
        link.send(&ToHost::Page {
            page,
            command: PageCommand::SetMuted { muted },
        })
        .map_err(BrowserError::from)
    }

    /// Sends one command to a page, if the engine is running.
    pub fn send(&self, page: PageId, command: PageCommand) -> Result<(), BrowserError> {
        if !self
            .lock()
            .link
            .as_ref()
            .is_some_and(|link| link.reaches(page))
        {
            return Err(BrowserError::NotRunning);
        }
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
    /// page since it last loaded. A personal page is always private from agents.
    pub fn hides_values(&self, page: PageId) -> bool {
        if self
            .lock()
            .pages
            .get(&page)
            .is_some_and(|entry| entry.owner.is_personal())
        {
            return true;
        }
        self.with_control(page, |control| control.hides_values())
            .unwrap_or(false)
    }

    /// A command the person made on a page through its view. What they type, edit or navigate to
    /// keeps the page from the agent until it navigates or the person shares it.
    pub fn person_input(
        self: &Arc<Self>,
        page: PageId,
        command: PageCommand,
    ) -> Result<(), BrowserError> {
        // Keys, text and edits can change what a field holds; a click or a scroll cannot.
        let changes_text = matches!(
            &command,
            PageCommand::Text { .. }
                | PageCommand::Key {
                    kind: KeyKind::Down,
                    ..
                }
                | PageCommand::Edit { .. }
        );
        if changes_text {
            let mut inner = self.lock();
            let touched = typed_by_person(&mut inner, page);
            if touched {
                self.publish(&mut inner);
            }
            drop(inner);
        }
        // A host's engine has its own clipboard; the person's is here.
        if let PageCommand::Edit {
            command: edit @ (EditCommand::Copy | EditCommand::Cut | EditCommand::Paste),
        } = command
            && self.remote_page(page).is_some()
        {
            let service = Arc::clone(self);
            std::thread::spawn(move || {
                if let Err(error) = service.remote_clipboard(page, edit) {
                    log::error!("clipboard of a remote page: {error}");
                }
            });
            return Ok(());
        }
        self.send(page, command)
    }

    fn remote_clipboard(&self, page: PageId, edit: EditCommand) -> Result<(), BrowserError> {
        if edit == EditCommand::Paste {
            let Some(text) = self.events.clipboard_read() else {
                return Ok(());
            };
            return self.send(page, PageCommand::Text { text });
        }
        let answer = self.cdp(
            page,
            "Runtime.evaluate",
            serde_json::json!({ "expression": SELECTED_TEXT, "returnByValue": true }),
            DIAGNOSTICS_TIMEOUT,
        )?;
        let selected = answer["result"]["value"].as_str().unwrap_or_default();
        if selected.is_empty() {
            return Ok(());
        }
        self.events.clipboard_write(selected.to_owned());
        if edit == EditCommand::Cut {
            self.send(page, PageCommand::Edit { command: edit })?;
        }
        Ok(())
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
            let ready = inner.pages.get(&page).is_some_and(|entry| entry.created);
            if !ready {
                return Err(BrowserError::NotRunning);
            }
            if !inner.page_is_agent(page) {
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
            let mut inner = self.lock();
            self.publish(&mut inner);
        }
        Ok(())
    }

    /// Takes a page out of the registry as the engine does when it closes the tab, for the tests of its callers.
    #[cfg(test)]
    pub(crate) fn remove_test_page(&self, page: PageId) {
        let mut inner = self.lock();
        let tab_id = inner.registry.tab_id_for_page(page).map(str::to_owned);
        inner.pages.remove(&page);
        inner.agent_pages.retain(|_, owned| *owned != page);
        if let Some(tab_id) = tab_id {
            let mut next = inner.registry.clone();
            next.remove_tab(&tab_id, now_secs());
            self.commit_registry_or_log(&mut inner, next);
        }
    }

    /// Puts a page in the registry as the engine would have made it, for the tests of its callers.
    #[cfg(test)]
    pub(crate) fn put_test_page(&self, owner: PageOwner, url: &str) -> PageId {
        let mut inner = self.lock();
        let tab_id = self
            .prepare_registry_tab(&mut inner, &owner, false, Some(url))
            .expect("test page tab");
        let page = inner.next_page;
        inner.next_page += 1;
        let mut entry = Page::new(owner, Some(tab_id.clone()));
        entry.created = true;
        entry.content.url = url.to_owned();
        inner.pages.insert(page, entry);
        inner.registry.bind_page(&tab_id, page);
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
    fn on_link_event(&self, event: LinkEvent) {
        match event {
            LinkEvent::Message(FromHost::Ready) => {
                let mut inner = self.lock();
                inner.engine = BrowserStatus::Running;
                self.publish(&mut inner);
            }
            LinkEvent::Message(FromHost::PageCreated { page }) => self.on_page_created(page),
            LinkEvent::Message(FromHost::PageClosed { page }) => {
                {
                    let mut inner = self.lock();
                    let tab_id = inner.registry.tab_id_for_page(page).map(str::to_owned);
                    if let Some(link) = &inner.link {
                        link.unroute(page);
                    }
                    inner.pages.remove(&page);
                    inner.agent_pages.retain(|_, owned| *owned != page);
                    if inner.shown == Some(page) {
                        inner.shown = None;
                    }
                    if let Some(tab_id) = tab_id {
                        inner
                            .session_tabs
                            .retain(|_, linked| linked.as_str() != tab_id.as_str());
                        inner
                            .tab_grants
                            .retain(|grant| grant.tab_id.as_str() != tab_id.as_str());
                        inner.tab_owners.remove(&tab_id);
                        let mut next = inner.registry.clone();
                        next.remove_tab(&tab_id, now_secs());
                        self.commit_registry_or_log(&mut inner, next);
                    }
                    self.publish(&mut inner);
                }
                surface::forget(page);
            }
            LinkEvent::Message(FromHost::Page { page, event }) => {
                self.on_page_event(page, event);
            }
            LinkEvent::Closed => {
                // Only this computer's engine ends this way; pages on hosts stay.
                let stopping = self.stopping.load(Ordering::Acquire);
                let pages: Vec<PageId> = {
                    let mut inner = self.lock();
                    let router = inner.link.clone();
                    let here = |page: &PageId| {
                        router
                            .as_ref()
                            .is_none_or(|link| link.remote(*page).is_none())
                    };
                    let pages: Vec<PageId> = inner
                        .pages
                        .keys()
                        .copied()
                        .filter(|page| here(page))
                        .collect();
                    for page in &pages {
                        if let Some(entry) = inner.pages.remove(page) {
                            entry.pointer.release();
                        }
                        inner.registry.unbind_page(*page);
                    }
                    inner.agent_pages.retain(|_, page| !pages.contains(page));
                    if inner.shown.is_some_and(|page| pages.contains(&page)) {
                        inner.shown = None;
                    }
                    if let Some(router) = &router {
                        router.set_local(None);
                    }
                    inner.engine = if stopping {
                        BrowserStatus::Stopped
                    } else {
                        BrowserStatus::Failed
                    };
                    inner.engine_error =
                        (!stopping).then(|| "the browser engine stopped".to_owned());
                    self.cdp_waiting().clear();
                    self.publish(&mut inner);
                    pages
                };
                for page in pages {
                    surface::forget(page);
                }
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
            .and_then(Page::engine_view)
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
        sync_frame_rate(&mut inner, page);
        self.publish(&mut inner);
    }

    fn on_page_event(&self, page: PageId, event: PageEvent) {
        match event {
            PageEvent::Frame {
                slot,
                width,
                height,
            } => {
                let Some(link) = self.lock().link.clone() else {
                    return;
                };
                // A frame is copied only when the person sees it, the list needs a picture, or a
                // remote surface is asking for frames of this page.
                let (shown, due, wanted) = {
                    let inner = self.lock();
                    (
                        (inner.shown == Some(page) && inner.visible)
                            || inner.pages.get(&page).is_some_and(|entry| entry.detached),
                        inner.pages.get(&page).is_some_and(|entry| {
                            entry
                                .thumbnail_at
                                .is_none_or(|at| at.elapsed() >= THUMBNAIL_INTERVAL)
                        }),
                        surface::wants_frame(page),
                    )
                };
                if shown || due || wanted {
                    let mut pixels = Vec::new();
                    if link
                        .copy_frame(page, slot, width, height, &mut pixels)
                        .is_ok()
                    {
                        if due && let Some(png) = page_thumbnail::encode(width, height, &pixels) {
                            self.store_thumbnail(page, &png);
                        }
                        let frame = Frame {
                            width,
                            height,
                            pixels,
                        };
                        if shown {
                            surface::publish(page, &frame);
                            self.frames.frame(page, frame);
                        } else if wanted {
                            surface::publish(page, frame);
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
                let mut history_visit: Option<(String, String)> = None;
                let mut history_title_update: Option<(String, String, String)> = None;
                let mut inner = self.lock();
                let mut page_metadata: Option<(String, bool, String)> = None;
                if let Some(entry) = inner.pages.get_mut(&page) {
                    if matches!(other, PageEvent::Loading { loading: true, .. }) {
                        entry.loads_started = entry.loads_started.wrapping_add(1);
                        entry.control.loaded();
                    }
                    entry.content.apply(&other);
                    match &other {
                        PageEvent::Address { .. } => {
                            let clean = history_address(&entry.content.url);
                            let effective = clean.is_some() && entry.last_history_url != clean;
                            entry.last_history_url = clean.clone();
                            if effective
                                && !entry.temporary
                                && let Some(url) = clean
                            {
                                history_visit = Some((entry.profile_key.clone(), url));
                            }
                        }
                        PageEvent::Title { .. } => {
                            if !entry.temporary
                                && let Some(url) = history_address(&entry.content.url)
                                && let Some(title) = history_title(&entry.content.title)
                            {
                                history_title_update =
                                    Some((entry.profile_key.clone(), url, title));
                            }
                        }
                        _ => {}
                    }
                    if let Some(tab_id) = entry.tab_id.clone() {
                        match &other {
                            PageEvent::Address { .. } => {
                                page_metadata = Some((tab_id, true, entry.content.url.clone()));
                            }
                            PageEvent::Title { .. } => {
                                page_metadata = Some((tab_id, false, entry.content.title.clone()));
                            }
                            _ => {}
                        }
                    }
                }
                if let Some((tab_id, is_address, value)) = page_metadata {
                    let now = now_secs();
                    let changed = if is_address {
                        inner
                            .registry
                            .note_tab_page(&tab_id, Some(&value), None, now)
                    } else {
                        inner
                            .registry
                            .note_tab_page(&tab_id, None, Some(&value), now)
                    };
                    if changed {
                        let tab = inner.registry.tab(&tab_id).cloned();
                        if let Some(tab) = tab
                            && let Err(error) = self.persist_tab_page_update(&tab)
                        {
                            log::error!("{error}");
                        }
                    }
                }
                self.publish(&mut inner);
                drop(inner);
                if let Some((profile_key, url)) = history_visit {
                    self.record_history_visit(&profile_key, &url);
                }
                if let Some((profile_key, url, title)) = history_title_update {
                    self.record_history_title(&profile_key, &url, &title);
                }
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
        let (link, engine) = {
            let mut inner = self.lock();
            inner.view = Some(view);
            let engine = match inner.pages.get_mut(&page) {
                Some(entry) => {
                    entry.view = Some(view);
                    entry.created.then(|| entry.engine_view().unwrap_or(view))
                }
                None => None,
            };
            (inner.link.clone(), engine)
        };
        if let (Some(link), Some(view)) = (link, engine) {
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

    /// Sets an explicit engine viewport for `page`. The engine keeps this size when the surface
    /// canvas resizes; the surface transport still uses the canvas size and scales input into it.
    /// A CDP metrics override fixes the device scale factor when CEF Resize alone does not apply it.
    pub fn set_page_viewport(
        &self,
        page: PageId,
        width: u32,
        height: u32,
        device_scale_factor: f32,
    ) -> Result<(), BrowserError> {
        if width == 0
            || height == 0
            || !device_scale_factor.is_finite()
            || device_scale_factor <= 0.0
        {
            return Err(BrowserError::Page(
                "viewport width, height and scale must be positive".to_owned(),
            ));
        }
        let viewport = PageViewport {
            width: width.clamp(1, 8192),
            height: height.clamp(1, 8192),
            device_scale_factor: device_scale_factor.clamp(0.1, 10.0),
        };
        let (link, previous, created, changed) = {
            let mut inner = self.lock();
            let link = inner.link.clone().ok_or(BrowserError::NotRunning)?;
            let entry = inner.pages.get_mut(&page).ok_or(BrowserError::NotRunning)?;
            let previous = entry.viewport;
            let changed = previous != Some(viewport);
            if changed {
                entry.viewport = Some(viewport);
            }
            (link, previous, entry.created, changed)
        };
        if !changed || !created {
            let mut inner = self.lock();
            self.publish(&mut inner);
            return Ok(());
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        let bounded = || {
            deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(500))
        };
        let read_viewport = || -> Option<(f64, f64, f64)> {
            let timeout = deadline.saturating_duration_since(Instant::now());
            if timeout.is_zero() {
                return None;
            }
            let answer = self
                .cdp(
                    page,
                    "Runtime.evaluate",
                    serde_json::json!({
                        "expression": "JSON.stringify({ width: innerWidth, height: innerHeight, dpr: devicePixelRatio })",
                        "returnByValue": true,
                        "silent": true,
                    }),
                    timeout.min(Duration::from_millis(250)),
                )
                .ok()?;
            let parsed: Value = serde_json::from_str(answer["result"]["value"].as_str()?).ok()?;
            Some((
                parsed["width"].as_f64()?,
                parsed["height"].as_f64()?,
                parsed["dpr"].as_f64()?,
            ))
        };
        let matches_viewport = |report: (f64, f64, f64), wanted: PageViewport| -> bool {
            (report.0 - f64::from(wanted.width)).abs() < 0.5
                && (report.1 - f64::from(wanted.height)).abs() < 0.5
                && (report.2 - f64::from(wanted.device_scale_factor)).abs() < 0.01
        };
        let wait_for = |wanted: PageViewport| -> bool {
            for _ in 0..30 {
                if Instant::now() >= deadline {
                    return false;
                }
                if read_viewport().is_some_and(|report| matches_viewport(report, wanted)) {
                    return true;
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(25).min(left));
            }
            false
        };
        let apply_metrics = |wanted: PageViewport, dont_set_visible_size: bool| -> bool {
            let timeout = bounded();
            if timeout.is_zero() {
                return false;
            }
            self.cdp(
                page,
                "Emulation.setDeviceMetricsOverride",
                serde_json::json!({
                    "width": wanted.width,
                    "height": wanted.height,
                    "deviceScaleFactor": f64::from(wanted.device_scale_factor),
                    "mobile": false,
                    "dontSetVisibleSize": dont_set_visible_size,
                }),
                timeout,
            )
            .is_ok()
        };
        let _ = self.cdp(
            page,
            "Emulation.clearDeviceMetricsOverride",
            serde_json::json!({}),
            bounded(),
        );
        if let Err(error) = link.send(&ToHost::Page {
            page,
            command: PageCommand::Resize {
                width: viewport.width,
                height: viewport.height,
                scale: viewport.device_scale_factor,
            },
        }) {
            let mut inner = self.lock();
            if let Some(entry) = inner.pages.get_mut(&page) {
                entry.viewport = previous;
            }
            self.publish(&mut inner);
            return Err(BrowserError::from(error));
        }
        let applied = wait_for(viewport)
            || (apply_metrics(viewport, true) && wait_for(viewport))
            || (apply_metrics(viewport, false) && wait_for(viewport));
        if applied {
            let mut inner = self.lock();
            self.publish(&mut inner);
            return Ok(());
        }
        let _ = self.cdp(
            page,
            "Emulation.clearDeviceMetricsOverride",
            serde_json::json!({}),
            bounded(),
        );
        let (link, target) = {
            let mut inner = self.lock();
            let default = inner.view;
            let target = inner
                .pages
                .get_mut(&page)
                .and_then(|entry| {
                    entry.viewport = previous;
                    entry.engine_view().or(default)
                })
                .unwrap_or(View {
                    width: 800,
                    height: 600,
                    scale: 1.0,
                });
            (inner.link.clone(), target)
        };
        if let Some(link) = link {
            let _ = link.send(&ToHost::Page {
                page,
                command: PageCommand::Resize {
                    width: target.width,
                    height: target.height,
                    scale: target.scale,
                },
            });
        }
        let restored = PageViewport {
            width: target.width,
            height: target.height,
            device_scale_factor: target.scale,
        };
        if !wait_for(restored) {
            let _ = apply_metrics(restored, true) && wait_for(restored)
                || apply_metrics(restored, false) && wait_for(restored);
        }
        let mut inner = self.lock();
        self.publish(&mut inner);
        Err(BrowserError::Page(format!(
            "the page did not apply the viewport {width}x{height} at device scale factor {device_scale_factor}"
        )))
    }

    /// Removes the explicit viewport of `page`, so the engine follows the surface canvas again.
    pub fn clear_page_viewport(&self, page: PageId) -> Result<(), BrowserError> {
        let (link, view, created) = {
            let mut inner = self.lock();
            let link = inner.link.clone().ok_or(BrowserError::NotRunning)?;
            let default = inner.view;
            let entry = inner.pages.get_mut(&page).ok_or(BrowserError::NotRunning)?;
            entry.viewport = None;
            let view = entry.engine_view().or(default).unwrap_or(View {
                width: 800,
                height: 600,
                scale: 1.0,
            });
            (link, view, entry.created)
        };
        if created {
            let deadline = Instant::now() + Duration::from_secs(3);
            let bounded = || {
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(500))
            };
            let _ = self.cdp(
                page,
                "Emulation.clearDeviceMetricsOverride",
                serde_json::json!({}),
                bounded(),
            );
            link.send(&ToHost::Page {
                page,
                command: PageCommand::Resize {
                    width: view.width,
                    height: view.height,
                    scale: view.scale,
                },
            })
            .map_err(BrowserError::from)?;
            let wanted = PageViewport {
                width: view.width,
                height: view.height,
                device_scale_factor: view.scale,
            };
            let read_viewport = || -> Option<(f64, f64, f64)> {
                let timeout = deadline.saturating_duration_since(Instant::now());
                if timeout.is_zero() {
                    return None;
                }
                let answer = self
                    .cdp(
                        page,
                        "Runtime.evaluate",
                        serde_json::json!({
                            "expression": "JSON.stringify({ width: innerWidth, height: innerHeight, dpr: devicePixelRatio })",
                            "returnByValue": true,
                            "silent": true,
                        }),
                        timeout.min(Duration::from_millis(250)),
                    )
                    .ok()?;
                let parsed: Value =
                    serde_json::from_str(answer["result"]["value"].as_str()?).ok()?;
                Some((
                    parsed["width"].as_f64()?,
                    parsed["height"].as_f64()?,
                    parsed["dpr"].as_f64()?,
                ))
            };
            let wait_for = || -> bool {
                for _ in 0..30 {
                    if Instant::now() >= deadline {
                        return false;
                    }
                    if read_viewport().is_some_and(|(width, height, dpr)| {
                        (width - f64::from(wanted.width)).abs() < 0.5
                            && (height - f64::from(wanted.height)).abs() < 0.5
                            && (dpr - f64::from(wanted.device_scale_factor)).abs() < 0.01
                    }) {
                        return true;
                    }
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return false;
                    }
                    std::thread::sleep(Duration::from_millis(25).min(left));
                }
                false
            };
            let apply_metrics = |dont_set_visible_size: bool| -> bool {
                let timeout = bounded();
                if timeout.is_zero() {
                    return false;
                }
                self.cdp(
                    page,
                    "Emulation.setDeviceMetricsOverride",
                    serde_json::json!({
                        "width": wanted.width,
                        "height": wanted.height,
                        "deviceScaleFactor": f64::from(wanted.device_scale_factor),
                        "mobile": false,
                        "dontSetVisibleSize": dont_set_visible_size,
                    }),
                    timeout,
                )
                .is_ok()
            };
            let restored = wait_for()
                || (apply_metrics(true) && wait_for())
                || (apply_metrics(false) && wait_for());
            if !restored {
                let mut inner = self.lock();
                self.publish(&mut inner);
                return Err(BrowserError::Page(
                    "the page did not restore its default viewport".to_owned(),
                ));
            }
        }
        let mut inner = self.lock();
        self.publish(&mut inner);
        Ok(())
    }

    /// The effective engine viewport of `page`: the explicit override when set, otherwise the size
    /// the surface canvas gave it.
    pub fn page_viewport(&self, page: PageId) -> Option<PageViewport> {
        let inner = self.lock();
        let entry = inner.pages.get(&page)?;
        if let Some(viewport) = entry.viewport {
            return Some(viewport);
        }
        entry.view.or(inner.view).map(|view| PageViewport {
            width: view.width,
            height: view.height,
            device_scale_factor: view.scale,
        })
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
        let link = self.lock().link.clone();
        if let Some(link) = link {
            // Stops this computer's process, which can take a moment. Hosts keep their pages.
            link.set_local(None);
            link.disconnect_hosts();
        }
        let pages: Vec<PageId> = {
            let mut inner = self.lock();
            let pages = inner.pages.keys().copied().collect();
            inner.pages.clear();
            inner.agent_pages.clear();
            inner.registry.clear_page_bindings();
            inner.shown = None;
            inner.engine = BrowserStatus::Stopped;
            inner.engine_error = None;
            self.publish(&mut inner);
            pages
        };
        for page in pages {
            surface::forget(page);
        }
    }
}

/// Whether a page is painted now: the shown page while the person sees the browser, or a page in
/// its own window.
fn wants_visible(inner: &Inner, page: PageId) -> bool {
    inner.pages.get(&page).is_some_and(|entry| entry.detached)
        || (inner.shown == Some(page) && inner.visible)
        || surface::wants_visible(page)
}

/// The frame rate the engine should run for `page`: full rate for a native or detached view,
/// otherwise the last surface budget, or 60 when no surface has set one.
fn desired_frame_rate(inner: &Inner, page: PageId) -> Option<u32> {
    let entry = inner.pages.get(&page)?;
    if entry.detached || (inner.shown == Some(page) && inner.visible) {
        Some(MAX_FRAME_RATE)
    } else {
        Some(
            entry
                .surface_fps
                .unwrap_or(MAX_FRAME_RATE)
                .clamp(MIN_FRAME_RATE, MAX_FRAME_RATE),
        )
    }
}

/// Sends a frame-rate command only when the engine's budget for the page changed.
fn sync_frame_rate(inner: &mut Inner, page: PageId) {
    let Some(desired) = desired_frame_rate(inner, page) else {
        return;
    };
    let link = inner.link.clone();
    let Some(entry) = inner.pages.get_mut(&page) else {
        return;
    };
    if !entry.created || entry.frame_rate == desired {
        return;
    }
    entry.frame_rate = desired;
    if let Some(link) = link {
        let _ = link.send(&ToHost::Page {
            page,
            command: PageCommand::FrameRate { fps: desired },
        });
    }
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
    mod registry_tests {
        include!("registry_tests.rs");
    }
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
        service.on_link_event(LinkEvent::Message(FromHost::PageClosed { page }));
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
