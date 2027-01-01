//! The browser of this host: one process that runs the engine and keeps its pages while desktops
//! come and go. Each connection is a desktop; it speaks protocol frames carrying
//! [`ClientMessage`]s and receives [`DaemonMessage`]s.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{self, BufReader};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use lynx_browser_protocol::engine::engine_files::{EngineState, host_path, read_status};
use lynx_browser_protocol::engine::engine_installer::install;
use lynx_browser_protocol::engine::engine_manifest::manifest_url;
use lynx_browser_protocol::file_name::valid_file_name;
use lynx_browser_protocol::frame_codec::Picture;
use lynx_browser_protocol::link::{HostLink, LinkEvent};
use lynx_browser_protocol::message::{
    FromHost, PROTOCOL_VERSION, PageCommand, PageEvent, PageId, ToHost,
};
use lynx_browser_protocol::remote::{
    ClientMessage, DaemonMessage, DownloadPlace, FRAMES_IN_FLIGHT, UploadedFile,
};
use lynx_browser_protocol::upload_guard;
use serde_json::{Value, json};

use crate::protocol::{self, Frame, Message, ServerEvent};
use crate::terminal_daemon::{host_shell, state_home};

pub(crate) const SOCKET: &str = "socket";
const LAUNCH_WAIT: Duration = Duration::from_secs(10);
const READY_WAIT: Duration = Duration::from_secs(30);
/// With no page and no desktop, the daemon leaves.
const IDLE: Duration = Duration::from_secs(10 * 60);
/// A page no desktop has asked for in this long is closed.
const ABANDONED: Duration = Duration::from_secs(24 * 60 * 60);
const DOWNLOAD_WAIT: Duration = Duration::from_secs(35);
const MAX_DOWNLOAD_BYTES: u64 = 100 * 1024 * 1024;
/// Messages a desktop may leave unread before it is dropped.
const MAX_QUEUED: usize = 10_000;

/// Daemons of different engine protocols do not mix.
// shortcut: two of them would share the profile folder; stop the old one on upgrade when the
// engine protocol changes often enough for that to matter.
pub(crate) fn dir() -> PathBuf {
    state_home()
        .join("browser")
        .join(format!("p{PROTOCOL_VERSION}"))
}

/// Connects to the host's browser process, starting it detached when it is not running.
pub fn connect() -> Result<UnixStream, String> {
    let dir = dir();
    let socket = dir.join(SOCKET);
    if let Ok(stream) = UnixStream::connect(&socket) {
        return Ok(stream);
    }
    crate::stdio::private_directory(&dir).map_err(|error| error.to_string())?;
    launch(&dir)?;
    let deadline = Instant::now() + LAUNCH_WAIT;
    loop {
        match UnixStream::connect(&socket) {
            Ok(stream) => return Ok(stream),
            Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
            Err(error) => return Err(format!("The browser process did not start: {error}")),
        }
    }
}

/// Through the account's shell, so the engine sees the environment a terminal would.
fn launch(dir: &Path) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let shell = host_shell();
    let posix = ["/bash", "/zsh"].iter().any(|name| shell.ends_with(name));
    let mut command = Command::new(if posix { shell.as_str() } else { "/bin/sh" });
    command
        .arg(if posix { "-lic" } else { "-lc" })
        .arg(r#"exec "$0" --browser-daemon "$1""#)
        .arg(executable)
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: setsid only affects the child being exec'd.
    unsafe {
        command.pre_exec(|| {
            rustix::process::setsid()
                .map(drop)
                .map_err(|error| io::Error::from_raw_os_error(error.raw_os_error()))
        });
    }
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

enum Out {
    Say(Box<DaemonMessage>),
    /// A frame is waiting, or room for one.
    Wake,
}

struct Client {
    queue: mpsc::SyncSender<Out>,
    stream: UnixStream,
    desktop: bool,
}

impl Client {
    fn say(&self, message: DaemonMessage) {
        if self.queue.try_send(Out::Say(Box::new(message))).is_err() {
            let _ = self.stream.shutdown(std::net::Shutdown::Both);
        }
    }

    fn wake(&self) {
        // A full queue is being drained, and draining it looks at the frames.
        let _ = self.queue.try_send(Out::Wake);
    }
}

#[derive(Clone)]
struct Latest {
    width: u32,
    height: u32,
    pixels: Arc<Vec<u8>>,
}

struct Page {
    key: String,
    /// The desktop that shows it, and the id it knows it by.
    owner: Option<(u64, PageId)>,
    abandoned: Instant,
    created: bool,
    /// What a desktop taking the page up has to be told.
    title: Option<PageEvent>,
    address: Option<PageEvent>,
    loading: Option<PageEvent>,
    frame: Option<Latest>,
    unsent: bool,
    in_flight: u32,
}

#[derive(Default)]
struct State {
    link: Option<Arc<HostLink>>,
    ready: bool,
    pages: HashMap<PageId, Page>,
    clients: HashMap<u64, Client>,
    next_page: PageId,
    installing: bool,
    /// Tools on their way: the request, who asked and which desktop is running it.
    tools: HashMap<u32, (u64, u64)>,
    next_tool: u32,
}

impl State {
    fn page_of(&self, client: u64, page: PageId) -> Option<PageId> {
        self.pages
            .iter()
            .find(|(_, entry)| entry.owner == Some((client, page)))
            .map(|(id, _)| *id)
    }

    fn engine(&self, message: &ToHost) {
        if let Some(link) = &self.link {
            let _ = link.send(message);
        }
    }

    fn command(&self, page: PageId, command: PageCommand) {
        self.engine(&ToHost::Page { page, command });
    }

    fn say(&self, client: u64, message: DaemonMessage) {
        if let Some(client) = self.clients.get(&client) {
            client.say(message);
        }
    }
}

pub(crate) const NO_DESKTOP: &str = "The browser tools need Lynx open on your computer and connected to this machine. Try again when it is.";

pub(crate) fn refusal(text: &str) -> Value {
    json!({ "isError": true, "content": [{ "type": "text", "text": text }] })
}

fn tool_done(text: &str) -> DaemonMessage {
    DaemonMessage::ToolDone {
        result: refusal(text),
    }
}

struct Daemon {
    home: PathBuf,
    state: Mutex<State>,
    changed: Condvar,
    /// One engine start at a time.
    starting: Mutex<()>,
}

/// Runs the host's browser until it has nothing left to keep.
pub fn serve(dir: &Path) -> io::Result<()> {
    crate::stdio::private_directory(dir)?;
    let guard = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(dir.join("lock"))?;
    if rustix::fs::flock(&guard, rustix::fs::FlockOperation::NonBlockingLockExclusive).is_err() {
        return Ok(());
    }
    let socket = dir.join(SOCKET);
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket)?;
    let daemon = Arc::new(Daemon {
        home: state_home(),
        state: Mutex::new(State::default()),
        changed: Condvar::new(),
        starting: Mutex::new(()),
    });
    let accepting = Arc::clone(&daemon);
    thread::spawn(move || {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        for stream in listener.incoming().flatten() {
            let daemon = Arc::clone(&accepting);
            thread::spawn(move || {
                let id = NEXT.fetch_add(1, Ordering::Relaxed);
                if let Err(error) = daemon.client(id, stream) {
                    eprintln!("browser client: {error}");
                }
                daemon.gone(id);
            });
        }
    });
    let mut idle_since = Instant::now();
    loop {
        thread::sleep(Duration::from_secs(5));
        let mut state = daemon.lock();
        let abandoned: Vec<PageId> = state
            .pages
            .iter()
            .filter(|(_, page)| page.owner.is_none() && page.abandoned.elapsed() >= ABANDONED)
            .map(|(id, _)| *id)
            .collect();
        for page in abandoned {
            state.pages.remove(&page);
            state.engine(&ToHost::ClosePage { page });
        }
        if !state.pages.is_empty() || !state.clients.is_empty() || state.installing {
            idle_since = Instant::now();
        } else if idle_since.elapsed() >= IDLE {
            let link = state.link.take();
            drop(state);
            drop(link);
            break;
        }
    }
    let _ = std::fs::remove_file(socket);
    Ok(())
}

impl Daemon {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn client(self: &Arc<Self>, id: u64, stream: UnixStream) -> io::Result<()> {
        let (queue, outgoing) = mpsc::sync_channel::<Out>(MAX_QUEUED);
        let writer = stream.try_clone()?;
        let daemon = Arc::clone(self);
        thread::spawn(move || daemon.write(id, outgoing, writer));
        let client = Client {
            queue,
            stream: stream.try_clone()?,
            desktop: false,
        };
        client.say(DaemonMessage::Status {
            status: read_status(&self.home),
        });
        self.lock().clients.insert(id, client);
        let mut input = BufReader::new(stream);
        while let Some(frame) = protocol::read(&mut input).map_err(io::Error::other)? {
            let Message::Browser(message) = frame.body else {
                return Err(io::ErrorKind::InvalidData.into());
            };
            self.apply(id, *message);
        }
        Ok(())
    }

    fn gone(&self, client: u64) {
        let mut state = self.lock();
        state.clients.remove(&client);
        let tools = std::mem::take(&mut state.tools);
        for (request, (asker, desktop)) in tools {
            if desktop == client {
                state.say(asker, tool_done(NO_DESKTOP));
            } else if asker != client {
                state.tools.insert(request, (asker, desktop));
            }
        }
        let mut hidden = Vec::new();
        for (id, page) in &mut state.pages {
            if page.owner.is_some_and(|(owner, _)| owner == client) {
                page.owner = None;
                page.abandoned = Instant::now();
                hidden.push(*id);
            }
        }
        // Nobody looks, so nothing is painted.
        for page in hidden {
            state.command(page, PageCommand::Visible { visible: false });
        }
    }

    /// Writes what one desktop is to hear, and its pages' pictures as it takes them.
    fn write(&self, client: u64, outgoing: mpsc::Receiver<Out>, mut stream: UnixStream) {
        // Keyed by both ids: a desktop that asks for a page again starts from a blank picture.
        let mut pictures: HashMap<(PageId, PageId), Picture> = HashMap::new();
        let send = |stream: &mut UnixStream, message: DaemonMessage| {
            protocol::write(
                stream,
                &Frame {
                    channel: 1,
                    seq: 0,
                    ack: 0,
                    body: Message::Event(ServerEvent::Browser(Box::new(message))),
                },
            )
        };
        while let Ok(out) = outgoing.recv() {
            if let Out::Say(message) = out
                && send(&mut stream, *message).is_err()
            {
                break;
            }
            while let Some((engine_page, page, latest)) = self.take_frame(client) {
                let picture = pictures.entry((engine_page, page)).or_default();
                let Ok(patches) = picture.diff(&latest.pixels, latest.width, latest.height) else {
                    continue;
                };
                if patches.is_empty() {
                    // Nothing to show, so nothing will be acknowledged.
                    self.acknowledge(client, page);
                    continue;
                }
                let count = patches.len();
                for (index, patch) in patches.into_iter().enumerate() {
                    let message = DaemonMessage::Frame {
                        page,
                        width: latest.width,
                        height: latest.height,
                        rect: patch.rect,
                        last: index + 1 == count,
                        data: patch.data,
                    };
                    if send(&mut stream, message).is_err() {
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                        return;
                    }
                }
            }
        }
        let _ = stream.shutdown(std::net::Shutdown::Both);
    }

    /// The newest picture of a page of `client` that has room to travel.
    fn take_frame(&self, client: u64) -> Option<(PageId, PageId, Latest)> {
        let mut state = self.lock();
        state.pages.iter_mut().find_map(|(id, page)| {
            let (owner, theirs) = page.owner?;
            if owner != client || !page.unsent || page.in_flight >= FRAMES_IN_FLIGHT {
                return None;
            }
            let latest = page.frame.clone()?;
            page.unsent = false;
            page.in_flight += 1;
            Some((*id, theirs, latest))
        })
    }

    fn acknowledge(&self, client: u64, page: PageId) {
        let mut state = self.lock();
        if let Some(id) = state.page_of(client, page)
            && let Some(entry) = state.pages.get_mut(&id)
        {
            entry.in_flight = entry.in_flight.saturating_sub(1);
        }
    }

    fn apply(self: &Arc<Self>, client: u64, message: ClientMessage) {
        match message {
            ClientMessage::Desktop => {
                if let Some(client) = self.lock().clients.get_mut(&client) {
                    client.desktop = true;
                }
            }
            ClientMessage::Tool(tool) => {
                let mut state = self.lock();
                // The desktop that attached last is the one the person is at.
                let desktop = state
                    .clients
                    .iter()
                    .filter(|(_, other)| other.desktop)
                    .map(|(id, _)| *id)
                    .max();
                let Some(desktop) = desktop else {
                    return state.say(client, tool_done(NO_DESKTOP));
                };
                state.next_tool = state.next_tool.wrapping_add(1);
                let request = state.next_tool;
                state.tools.insert(request, (client, desktop));
                state.say(desktop, DaemonMessage::Tool { request, tool });
            }
            ClientMessage::ToolResult { request, result } => {
                let mut state = self.lock();
                if state
                    .tools
                    .get(&request)
                    .is_some_and(|(_, by)| *by == client)
                    && let Some((asker, _)) = state.tools.remove(&request)
                {
                    state.say(asker, DaemonMessage::ToolDone { result });
                }
            }
            ClientMessage::Start => {
                let answer = match self.ensure_engine() {
                    Ok(()) => DaemonMessage::Ready,
                    Err(message) => DaemonMessage::Failed { message },
                };
                self.lock().say(client, answer);
            }
            ClientMessage::Install { force } => {
                let daemon = Arc::clone(self);
                thread::spawn(move || daemon.install(client, force));
            }
            ClientMessage::Open {
                page,
                key,
                profile_key,
                temporary,
            } => self.open(client, page, key, profile_key, temporary),
            ClientMessage::Engine {
                message: ToHost::ClosePage { page },
            } => {
                let mut state = self.lock();
                if let Some(id) = state.page_of(client, page) {
                    state.pages.remove(&id);
                    state.engine(&ToHost::ClosePage { page: id });
                }
            }
            ClientMessage::Engine {
                message: ToHost::Page { page, command },
            } => {
                let state = self.lock();
                if let PageCommand::ArmDownload { directory, .. } = &command
                    && !Path::new(directory).starts_with(self.downloads())
                {
                    return;
                }
                if let Some(id) = state.page_of(client, page) {
                    state.command(id, command);
                }
            }
            ClientMessage::Engine { .. } => {}
            ClientMessage::FrameAck { page } => {
                self.acknowledge(client, page);
                if let Some(client) = self.lock().clients.get(&client) {
                    client.wake();
                }
            }
            ClientMessage::CheckUpload {
                request,
                worktree,
                path,
            } => {
                let file = upload_guard::resolve(&worktree, &path).and_then(|file| {
                    Ok(UploadedFile {
                        path: file
                            .path
                            .to_str()
                            .ok_or("the file path is not valid text")?
                            .to_owned(),
                        digest: file.digest(),
                        name: file.name,
                        relative: file.relative,
                        bytes: file.bytes,
                    })
                });
                self.lock()
                    .say(client, DaemonMessage::Upload { request, file });
            }
            ClientMessage::PrepareDownload {
                request,
                owner,
                file_name,
            } => {
                let place = self.download_place(&owner, &file_name);
                self.lock()
                    .say(client, DaemonMessage::DownloadPlace { request, place });
            }
            ClientMessage::AwaitDownload { request, token } => {
                let daemon = Arc::clone(self);
                thread::spawn(move || {
                    let bytes = daemon.await_download(&token);
                    daemon
                        .lock()
                        .say(client, DaemonMessage::DownloadResult { request, bytes });
                });
            }
        }
    }

    fn open(
        self: &Arc<Self>,
        client: u64,
        page: PageId,
        key: String,
        profile_key: String,
        temporary: bool,
    ) {
        if let Err(message) = self.ensure_engine() {
            return self.lock().say(client, DaemonMessage::Failed { message });
        }
        let mut state = self.lock();
        let kept = state
            .pages
            .iter()
            .find(|(_, entry)| entry.key == key)
            .map(|(id, _)| *id);
        if let Some(id) = kept {
            let Some(entry) = state.pages.get_mut(&id) else {
                return;
            };
            entry.owner = Some((client, page));
            entry.unsent = entry.frame.is_some();
            entry.in_flight = 0;
            let created = entry.created;
            let told: Vec<PageEvent> = [&entry.title, &entry.address, &entry.loading]
                .into_iter()
                .flatten()
                .cloned()
                .collect();
            state.say(
                client,
                DaemonMessage::Opened {
                    page,
                    adopted: true,
                },
            );
            if created {
                state.say(
                    client,
                    DaemonMessage::Engine {
                        message: FromHost::PageCreated { page },
                    },
                );
                // The desktop turns the DevTools domains on again.
                for event in told.into_iter().chain([PageEvent::DevToolsAttached]) {
                    state.say(
                        client,
                        DaemonMessage::Engine {
                            message: FromHost::Page { page, event },
                        },
                    );
                }
            }
            if let Some(client) = state.clients.get(&client) {
                client.wake();
            }
            return;
        }
        state.next_page += 1;
        let id = state.next_page;
        state.pages.insert(
            id,
            Page {
                key,
                owner: Some((client, page)),
                abandoned: Instant::now(),
                created: false,
                title: None,
                address: None,
                loading: None,
                frame: None,
                unsent: false,
                in_flight: 0,
            },
        );
        state.say(
            client,
            DaemonMessage::Opened {
                page,
                adopted: false,
            },
        );
        state.engine(&ToHost::CreatePage {
            page: id,
            profile_key,
            temporary,
        });
    }

    fn ensure_engine(self: &Arc<Self>) -> Result<(), String> {
        let _one_at_a_time = self.starting.lock().unwrap_or_else(PoisonError::into_inner);
        if self
            .lock()
            .link
            .as_ref()
            .is_some_and(|link| link.is_alive())
        {
            return Ok(());
        }
        match read_status(&self.home).state {
            EngineState::Ready => {}
            EngineState::Missing => {
                return Err("The browser engine is not installed on this machine.".to_owned());
            }
            EngineState::Outdated => {
                return Err("The browser engine on this machine is out of date.".to_owned());
            }
        }
        let host = host_path(&self.home);
        let daemon = Arc::downgrade(self);
        let events = move |event| {
            if let Some(daemon) = daemon.upgrade() {
                daemon.engine_said(event);
            }
        };
        let link = HostLink::spawn_with_cache(&host, &self.home.join("browser-profiles"), events)
            .map_err(|error| start_failure(&host, &error.to_string()))?;
        let mut state = self.lock();
        state.link = Some(Arc::new(link));
        let (mut state, _) = self
            .changed
            .wait_timeout_while(state, READY_WAIT, |state| {
                !state.ready && state.link.is_some()
            })
            .unwrap_or_else(PoisonError::into_inner);
        if state.ready && state.link.is_some() {
            Ok(())
        } else {
            let link = state.link.take();
            drop(state);
            drop(link);
            Err(start_failure(&host, "the engine did not become ready"))
        }
    }

    fn engine_said(&self, event: LinkEvent) {
        match event {
            LinkEvent::Message(FromHost::Ready) => {
                self.lock().ready = true;
                self.changed.notify_all();
            }
            LinkEvent::Message(FromHost::PageCreated { page }) => {
                let mut state = self.lock();
                let Some(entry) = state.pages.get_mut(&page) else {
                    return;
                };
                entry.created = true;
                if let Some((client, theirs)) = entry.owner {
                    state.say(
                        client,
                        DaemonMessage::Engine {
                            message: FromHost::PageCreated { page: theirs },
                        },
                    );
                }
            }
            LinkEvent::Message(FromHost::PageClosed { page }) => {
                let mut state = self.lock();
                if let Some((client, theirs)) =
                    state.pages.remove(&page).and_then(|page| page.owner)
                {
                    state.say(
                        client,
                        DaemonMessage::Engine {
                            message: FromHost::PageClosed { page: theirs },
                        },
                    );
                }
            }
            LinkEvent::Message(FromHost::Page { page, event }) => self.page_said(page, event),
            LinkEvent::Closed => {
                let mut state = self.lock();
                state.ready = false;
                let link = state.link.take();
                for (_, page) in std::mem::take(&mut state.pages) {
                    if let Some((client, theirs)) = page.owner {
                        state.say(
                            client,
                            DaemonMessage::Engine {
                                message: FromHost::PageClosed { page: theirs },
                            },
                        );
                    }
                }
                drop(state);
                drop(link);
                self.changed.notify_all();
            }
        }
    }

    fn page_said(&self, page: PageId, event: PageEvent) {
        if let PageEvent::Frame {
            slot,
            width,
            height,
        } = event
        {
            let Some(link) = self.lock().link.clone() else {
                return;
            };
            let mut pixels = Vec::new();
            let copied = link.copy_frame(slot, width, height, &mut pixels).is_ok();
            let _ = link.send(&ToHost::FrameDone { slot });
            let mut state = self.lock();
            if copied && let Some(entry) = state.pages.get_mut(&page) {
                entry.frame = Some(Latest {
                    width,
                    height,
                    pixels: Arc::new(pixels),
                });
                entry.unsent = true;
                if let Some((client, _)) = entry.owner
                    && let Some(client) = state.clients.get(&client)
                {
                    client.wake();
                }
            }
            return;
        }
        let mut state = self.lock();
        let Some(entry) = state.pages.get_mut(&page) else {
            return;
        };
        match &event {
            PageEvent::Title { .. } => entry.title = Some(event.clone()),
            PageEvent::Address { .. } => entry.address = Some(event.clone()),
            PageEvent::Loading { .. } => entry.loading = Some(event.clone()),
            _ => {}
        }
        if let Some((client, theirs)) = entry.owner {
            state.say(
                client,
                DaemonMessage::Engine {
                    message: FromHost::Page {
                        page: theirs,
                        event,
                    },
                },
            );
        }
    }

    fn install(&self, client: u64, force: bool) {
        {
            let mut state = self.lock();
            if state.installing || (!state.pages.is_empty() && force) {
                let message = if state.installing {
                    "An engine is being installed already."
                } else {
                    "Close this machine's browser tabs before installing the engine again."
                };
                return state.say(
                    client,
                    DaemonMessage::Failed {
                        message: message.to_owned(),
                    },
                );
            }
            state.installing = true;
        }
        let result = install(&self.home, &manifest_url(), force, &mut |progress| {
            self.lock()
                .say(client, DaemonMessage::Progress { progress });
        });
        let mut state = self.lock();
        state.installing = false;
        let answer = match result {
            Ok(()) => DaemonMessage::Status {
                status: read_status(&self.home),
            },
            Err(error) => DaemonMessage::Failed {
                message: error.to_string(),
            },
        };
        state.say(client, answer);
    }

    fn downloads(&self) -> PathBuf {
        self.home.join("browser-downloads")
    }

    fn download_place(&self, owner: &str, file_name: &str) -> Result<DownloadPlace, String> {
        valid_file_name(file_name)?;
        if owner.is_empty() || !owner.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("the download's owner is not valid".to_owned());
        }
        let directory = self.downloads().join(owner);
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&directory)
            .map_err(|error| format!("could not create the downloads folder: {error}"))?;
        crate::stdio::private_directory(&directory)
            .map_err(|error| format!("the downloads folder is not usable: {error}"))?;
        let path = directory.join(file_name);
        if path.symlink_metadata().is_ok() {
            return Err("the file already exists; choose another name".to_owned());
        }
        let text = |path: &Path| {
            path.to_str()
                .map(str::to_owned)
                .ok_or_else(|| "the downloads folder path is not valid text".to_owned())
        };
        Ok(DownloadPlace {
            token: uuid::Uuid::new_v4().simple().to_string(),
            directory: text(&directory)?,
            path: text(&path)?,
        })
    }

    /// The engine writes its result beside the file; this reads it once.
    fn await_download(&self, token: &str) -> Result<u64, String> {
        if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("the download token is not valid".to_owned());
        }
        let name = format!(".lynx-dl-{token}.json");
        let started = Instant::now();
        while started.elapsed() < DOWNLOAD_WAIT {
            let found = std::fs::read_dir(self.downloads())
                .into_iter()
                .flatten()
                .flatten()
                .map(|owner| owner.path().join(&name))
                .find(|path| path.is_file());
            if let Some(result) = found {
                return read_download(&result);
            }
            thread::sleep(Duration::from_millis(50));
        }
        Err("the download did not finish in time".to_owned())
    }
}

fn read_download(result: &Path) -> Result<u64, String> {
    let bytes = std::fs::read(result)
        .map_err(|error| format!("could not read the download result: {error}"))?;
    let _ = std::fs::remove_file(result);
    let value: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|_| "the download result was not readable".to_owned())?;
    if value["ok"] != true {
        return Err(value["message"]
            .as_str()
            .filter(|message| !message.is_empty())
            .unwrap_or("the download failed")
            .to_owned());
    }
    let path = value["path"]
        .as_str()
        .map(Path::new)
        .filter(|path| path.parent() == result.parent())
        .ok_or("the download wrote an unexpected file")?;
    let metadata = path
        .symlink_metadata()
        .map_err(|error| format!("the downloaded file is not there: {error}"))?;
    if !metadata.is_file() || metadata.len() > MAX_DOWNLOAD_BYTES {
        return Err("the downloaded file is not usable".to_owned());
    }
    Ok(metadata.len())
}

/// Why the engine did not start, naming the system libraries it misses when that is the reason.
fn start_failure(host: &Path, reason: &str) -> String {
    let missing: Vec<String> = Command::new("ldd")
        .arg(host)
        .env("LD_LIBRARY_PATH", host.parent().unwrap_or(Path::new("/")))
        .output()
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter(|line| line.contains("not found"))
                .filter_map(|line| line.split_whitespace().next().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if missing.is_empty() {
        format!("The browser engine did not start on this machine: {reason}")
    } else {
        format!(
            "The browser engine needs system libraries this machine does not have: {}. Install them with its package manager.",
            missing.join(", ")
        )
    }
}
