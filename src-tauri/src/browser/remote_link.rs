//! The desktop's side of a host's browser: one line on the host's transfer connection, a mirror of
//! the pages it has there, and what has to be said again after the connection drops.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use lynx_browser_protocol::engine::engine_files::{EngineState, EngineStatus};
use lynx_browser_protocol::engine::engine_installer::EngineProgress;
use lynx_browser_protocol::frame_codec::Picture;
use lynx_browser_protocol::link::LinkError;
use lynx_browser_protocol::message::{FromHost, PageCommand, PageEvent, PageId, ToHost};
use lynx_browser_protocol::remote::{ClientMessage, DaemonMessage, HostTool};
use lynx_server::protocol::{Message, STREAM_WINDOW, ServerEvent};
use serde_json::{Value, json};

use crate::remote::server_connection::{Connection, Endpoint};

/// The frame slot that means "the picture is in the remote mirror".
pub const REMOTE_SLOT: u8 = u8::MAX;

const POLL: Duration = Duration::from_millis(200);
const RETRY: Duration = Duration::from_secs(2);
const CONNECT_WAIT: Duration = Duration::from_secs(30);
const START_WAIT: Duration = Duration::from_secs(45);
const INSTALL_WAIT: Duration = Duration::from_secs(20 * 60);
const REQUEST_WAIT: Duration = Duration::from_secs(20);
/// Tools of one host that may run at once, as for its terminals.
const MAX_TOOLS: usize = 8;

pub enum RemoteEvent {
    Engine(FromHost),
    Progress(EngineProgress),
    /// A tool an agent on the host called; the answer is its result.
    Tool(Box<HostTool>),
}

type Events = Box<dyn Fn(RemoteEvent) -> Option<Value> + Send + Sync>;

/// What the desktop knows of one page on the host.
#[derive(Default)]
struct Mirror {
    key: String,
    profile_key: String,
    temporary: bool,
    url: String,
    /// The last of each state command, said again on a new connection.
    visible: Option<PageCommand>,
    size: Option<PageCommand>,
    rate: Option<PageCommand>,
    focus: Option<PageCommand>,
    picture: Picture,
    created: bool,
    adopted: bool,
    /// The host lost the page and made a blank one, which has to load again.
    reload: bool,
}

#[derive(Default)]
struct Shared {
    line: Option<(Arc<Connection>, u32)>,
    pages: HashMap<PageId, Mirror>,
    /// Pages closed while the host could not be told.
    closing: Vec<(PageId, String, String, bool)>,
    status: Option<EngineStatus>,
    /// The answer to `Start` or `Install`.
    engine: Option<Result<(), String>>,
    installing: bool,
    requests: HashMap<u32, mpsc::Sender<DaemonMessage>>,
    error: Option<String>,
}

pub struct RemoteLink {
    name: String,
    endpoint: Arc<Endpoint>,
    events: Events,
    shared: Mutex<Shared>,
    changed: Condvar,
    closed: AtomicBool,
    next_request: AtomicU32,
    /// Someone asked for this host's browser, so the connection is opened for it.
    wanted: AtomicBool,
    tools: AtomicUsize,
}

impl RemoteLink {
    pub fn start(name: String, endpoint: Arc<Endpoint>, events: Events) -> Arc<Self> {
        let link = Arc::new(Self {
            name,
            endpoint,
            events,
            shared: Mutex::default(),
            changed: Condvar::new(),
            closed: AtomicBool::new(false),
            next_request: AtomicU32::new(1),
            wanted: AtomicBool::new(false),
            tools: AtomicUsize::new(0),
        });
        let follower = Arc::clone(&link);
        thread::spawn(move || follower.follow());
        link
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire) || self.endpoint.is_closed()
    }

    fn unreachable(&self, shared: &Shared) -> String {
        match &shared.error {
            Some(error) => format!("Could not reach {}: {error}", self.name),
            None => format!("Could not reach {}.", self.name),
        }
    }

    /// Waits for the line to the host.
    fn connected(&self) -> Result<MutexGuard<'_, Shared>, String> {
        self.wanted.store(true, Ordering::Release);
        let (shared, _) = self
            .changed
            .wait_timeout_while(self.lock(), CONNECT_WAIT, |shared| shared.line.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        if shared.line.is_none() {
            return Err(self.unreachable(&shared));
        }
        Ok(shared)
    }

    fn say(shared: &Shared, message: ClientMessage) -> Result<(), LinkError> {
        let Some((connection, channel)) = &shared.line else {
            return Err(LinkError::Closed);
        };
        connection
            .send_on_wait(*channel, || Message::Browser(Box::new(message.clone())))
            .map_err(|_| LinkError::Closed)
    }

    /// Starts the host's engine, if it is not running.
    pub fn ensure(&self) -> Result<(), String> {
        let mut shared = self.connected()?;
        shared.engine = None;
        Self::say(&shared, ClientMessage::Start).map_err(|_| self.unreachable(&shared))?;
        self.engine_answer(shared, START_WAIT)
    }

    fn engine_answer(&self, shared: MutexGuard<'_, Shared>, wait: Duration) -> Result<(), String> {
        let (shared, _) = self
            .changed
            .wait_timeout_while(shared, wait, |shared| {
                shared.engine.is_none() && shared.line.is_some()
            })
            .unwrap_or_else(PoisonError::into_inner);
        shared
            .engine
            .clone()
            .unwrap_or_else(|| Err(self.unreachable(&shared)))
    }

    /// What engine the host has.
    pub fn status(&self) -> Result<EngineStatus, String> {
        let shared = self.connected()?;
        let (shared, _) = self
            .changed
            .wait_timeout_while(shared, REQUEST_WAIT, |shared| shared.status.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        shared
            .status
            .clone()
            .ok_or_else(|| self.unreachable(&shared))
    }

    /// Installs the engine on the host; progress comes as events.
    pub fn install(&self, force: bool) -> Result<EngineStatus, String> {
        let mut shared = self.connected()?;
        shared.engine = None;
        shared.installing = true;
        Self::say(&shared, ClientMessage::Install { force })
            .map_err(|_| self.unreachable(&shared))?;
        let result = self.engine_answer(shared, INSTALL_WAIT);
        self.lock().installing = false;
        result?;
        self.status()
    }

    /// One numbered question to the host.
    pub fn request(
        &self,
        message: impl FnOnce(u32) -> ClientMessage,
        wait: Duration,
    ) -> Result<DaemonMessage, String> {
        let request = self.next_request.fetch_add(1, Ordering::Relaxed);
        let (sender, answer) = mpsc::channel();
        {
            let mut shared = self.connected()?;
            shared.requests.insert(request, sender);
            Self::say(&shared, message(request)).map_err(|_| self.unreachable(&shared))?;
        }
        let answer = answer.recv_timeout(wait.max(REQUEST_WAIT));
        self.lock().requests.remove(&request);
        answer.map_err(|_| format!("{} did not answer.", self.name))
    }

    /// Whether the host already had this page running when it was opened.
    pub fn adopted(&self, page: PageId) -> bool {
        self.lock()
            .pages
            .get(&page)
            .is_some_and(|mirror| mirror.adopted)
    }

    /// An engine command for a page the host keeps by `key`. State is kept while the host is away;
    /// anything else is refused then.
    pub fn send(&self, message: &ToHost, key: &str) -> Result<(), LinkError> {
        let mut shared = self.lock();
        match message {
            ToHost::CreatePage {
                page,
                profile_key,
                temporary,
            } => {
                let mirror = Mirror {
                    key: key.to_owned(),
                    profile_key: profile_key.clone(),
                    temporary: *temporary,
                    ..Mirror::default()
                };
                let open = open_message(*page, &mirror);
                shared.pages.insert(*page, mirror);
                // While offline it goes out with the next connection.
                let _ = Self::say(&shared, open);
                Ok(())
            }
            ToHost::ClosePage { page } => {
                let mirror = shared.pages.remove(page);
                if Self::say(
                    &shared,
                    ClientMessage::Engine {
                        message: message.clone(),
                    },
                )
                .is_err()
                    && let Some(mirror) = mirror
                {
                    shared
                        .closing
                        .push((*page, mirror.key, mirror.profile_key, mirror.temporary));
                }
                Ok(())
            }
            ToHost::Page { page, command } => {
                let Some(mirror) = shared.pages.get_mut(page) else {
                    return Ok(());
                };
                let state = match command {
                    PageCommand::Visible { .. } => Some(&mut mirror.visible),
                    PageCommand::Resize { .. } => Some(&mut mirror.size),
                    PageCommand::FrameRate { .. } => Some(&mut mirror.rate),
                    PageCommand::Focus { .. } => Some(&mut mirror.focus),
                    _ => None,
                };
                let kept = state.is_some();
                if let Some(state) = state {
                    *state = Some(command.clone());
                }
                if let PageCommand::Navigate { url } = command {
                    mirror.url.clone_from(url);
                }
                // A move that cannot go now is worth nothing later: never wait for it.
                if matches!(command, PageCommand::MouseMove { .. }) {
                    if let Some((connection, channel)) = &shared.line {
                        let _ = connection.send_on(
                            *channel,
                            Message::Browser(Box::new(ClientMessage::Engine {
                                message: message.clone(),
                            })),
                        );
                    }
                    return Ok(());
                }
                match Self::say(
                    &shared,
                    ClientMessage::Engine {
                        message: message.clone(),
                    },
                ) {
                    Err(_) if kept => Ok(()),
                    result => result,
                }
            }
            ToHost::FrameDone { .. } | ToHost::Shutdown => Ok(()),
        }
    }

    pub fn copy_frame(&self, page: PageId, width: u32, height: u32, out: &mut Vec<u8>) -> bool {
        let shared = self.lock();
        let Some(picture) = shared.pages.get(&page).map(|mirror| &mirror.picture) else {
            return false;
        };
        if (picture.width, picture.height) != (width, height) {
            return false;
        }
        out.clear();
        out.extend_from_slice(&picture.pixels);
        true
    }

    fn follow(self: Arc<Self>) {
        while !self.is_closed() {
            // Attached only for agents' tools: go along with the connection, never open one.
            if !self.wanted.load(Ordering::Acquire) && !self.endpoint.is_connected() {
                thread::sleep(POLL);
                continue;
            }
            match self.endpoint.bulk() {
                Ok(connection) => self.converse(&connection),
                Err(error) => {
                    self.lock().error = Some(error.to_string());
                    self.changed.notify_all();
                }
            }
            thread::sleep(RETRY);
        }
    }

    /// One connection's worth of the line.
    fn converse(self: &Arc<Self>, connection: &Arc<Connection>) {
        let (events, incoming) = mpsc::sync_channel(STREAM_WINDOW);
        let Ok(channel) = connection.register_stream(events) else {
            return;
        };
        if connection
            .send_on_wait(channel, || Message::BrowserAttach)
            .is_err()
        {
            connection.close_stream(channel);
            return;
        }
        {
            let mut shared = self.lock();
            shared.line = Some((Arc::clone(connection), channel));
            shared.error = None;
            self.say_again(&mut shared);
        }
        self.changed.notify_all();
        while !self.closed.load(Ordering::Acquire) {
            match incoming.recv_timeout(POLL) {
                Ok(ServerEvent::Browser(message)) => {
                    let _ = connection.send_on_wait(channel, || Message::StreamCredit);
                    self.heard(*message);
                }
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        connection.close_stream(channel);
        self.lost();
    }

    /// Takes up the pages on a new connection, and closes the ones closed meanwhile.
    fn say_again(&self, shared: &mut Shared) {
        let _ = Self::say(shared, ClientMessage::Desktop);
        for (page, key, profile_key, temporary) in std::mem::take(&mut shared.closing) {
            let _ = Self::say(
                shared,
                ClientMessage::Open {
                    page,
                    key,
                    profile_key,
                    temporary,
                },
            );
            let _ = Self::say(
                shared,
                ClientMessage::Engine {
                    message: ToHost::ClosePage { page },
                },
            );
        }
        let mut messages = Vec::new();
        for (page, mirror) in &mut shared.pages {
            // The host starts this connection from a blank picture.
            mirror.picture = Picture::default();
            messages.push(open_message(*page, mirror));
            messages.extend(
                [&mirror.size, &mirror.visible, &mirror.rate, &mirror.focus]
                    .into_iter()
                    .flatten()
                    .map(|command| ClientMessage::Engine {
                        message: ToHost::Page {
                            page: *page,
                            command: command.clone(),
                        },
                    }),
            );
        }
        for message in messages {
            let _ = Self::say(shared, message);
        }
    }

    fn lost(&self) {
        let pages: Vec<(PageId, String)> = {
            let mut shared = self.lock();
            shared.line = None;
            shared.status = None;
            shared.requests.clear();
            shared
                .pages
                .iter()
                .map(|(page, mirror)| (*page, mirror.url.clone()))
                .collect()
        };
        self.changed.notify_all();
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        for (page, url) in pages {
            (self.events)(RemoteEvent::Engine(FromHost::Page {
                page,
                event: PageEvent::LoadFailed {
                    url,
                    message: format!("Reconnecting to {}…", self.name),
                },
            }));
        }
    }

    fn heard(self: &Arc<Self>, message: DaemonMessage) {
        match message {
            DaemonMessage::Tool { request, tool } => self.run_tool(request, tool),
            // Only the asking side hears this.
            DaemonMessage::ToolDone { .. } => {}
            DaemonMessage::Status { status } => {
                let mut shared = self.lock();
                if shared.installing && status.state == EngineState::Ready {
                    shared.engine = Some(Ok(()));
                }
                shared.status = Some(status);
            }
            DaemonMessage::Ready => {
                let mut shared = self.lock();
                if !shared.installing {
                    shared.engine = Some(Ok(()));
                }
            }
            DaemonMessage::Failed { message } => self.lock().engine = Some(Err(message)),
            DaemonMessage::Progress { progress } => {
                (self.events)(RemoteEvent::Progress(progress));
            }
            DaemonMessage::Opened { page, adopted } => {
                if let Some(mirror) = self.lock().pages.get_mut(&page) {
                    mirror.reload = !adopted && mirror.created;
                    mirror.adopted = adopted;
                }
            }
            DaemonMessage::Engine { message } => self.engine_said(message),
            DaemonMessage::Frame {
                page,
                width,
                height,
                rect,
                last,
                data,
            } => {
                let applied =
                    self.lock().pages.get_mut(&page).is_some_and(|mirror| {
                        mirror.picture.apply(width, height, rect, &data).is_ok()
                    });
                if last {
                    if applied {
                        (self.events)(RemoteEvent::Engine(FromHost::Page {
                            page,
                            event: PageEvent::Frame {
                                slot: REMOTE_SLOT,
                                width,
                                height,
                            },
                        }));
                    }
                    let _ = Self::say(&self.lock(), ClientMessage::FrameAck { page });
                }
            }
            DaemonMessage::Upload { request, .. }
            | DaemonMessage::DownloadPlace { request, .. }
            | DaemonMessage::DownloadResult { request, .. } => {
                if let Some(waiting) = self.lock().requests.remove(&request) {
                    let _ = waiting.send(message);
                }
            }
        }
        self.changed.notify_all();
    }

    /// Off this thread: a tool waits for frames and events this one brings.
    fn run_tool(self: &Arc<Self>, request: u32, tool: Box<HostTool>) {
        let link = Arc::clone(self);
        thread::spawn(move || {
            let result = if link.tools.fetch_add(1, Ordering::AcqRel) < MAX_TOOLS {
                (link.events)(RemoteEvent::Tool(tool))
            } else {
                Some(json!({
                    "isError": true,
                    "content": [{"type": "text", "text": "Too many Lynx tools are in progress."}],
                }))
            };
            link.tools.fetch_sub(1, Ordering::AcqRel);
            let result = result.unwrap_or(Value::Null);
            let _ = Self::say(&link.lock(), ClientMessage::ToolResult { request, result });
        });
    }

    fn engine_said(&self, event: FromHost) {
        match &event {
            FromHost::PageCreated { page } => {
                let reload = {
                    let mut shared = self.lock();
                    shared.pages.get_mut(page).and_then(|mirror| {
                        mirror.created = true;
                        std::mem::take(&mut mirror.reload).then(|| mirror.url.clone())
                    })
                };
                if let Some(url) = reload.filter(|url| !url.is_empty()) {
                    let _ = Self::say(
                        &self.lock(),
                        ClientMessage::Engine {
                            message: ToHost::Page {
                                page: *page,
                                command: PageCommand::Navigate { url },
                            },
                        },
                    );
                }
            }
            FromHost::PageClosed { page } => {
                self.lock().pages.remove(page);
            }
            FromHost::Page {
                page,
                event: PageEvent::Address { url },
            } => {
                if let Some(mirror) = self.lock().pages.get_mut(page) {
                    mirror.url.clone_from(url);
                }
            }
            _ => {}
        }
        (self.events)(RemoteEvent::Engine(event));
    }
}

fn open_message(page: PageId, mirror: &Mirror) -> ClientMessage {
    ClientMessage::Open {
        page,
        key: mirror.key.clone(),
        profile_key: mirror.profile_key.clone(),
        temporary: mirror.temporary,
    }
}

/// How long a download may take to be reported by the host.
pub const DOWNLOAD_ANSWER: Duration = Duration::from_secs(40);
