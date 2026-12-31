//! The CEF side of the host: the handlers that turn engine callbacks into protocol messages, and
//! the functions that turn protocol commands into engine calls. Everything here runs on the main
//! thread, which is CEF's UI thread, so the state is thread-local.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;

use cef::*;
use lynx_browser_protocol::frame_buffer::{FrameBuffer, MAX_HEIGHT, MAX_WIDTH, SlotPool};
use lynx_browser_protocol::message::{
    EditCommand, FromHost, NoticeKind, PageCommand, PageEvent, PageId, ToHost, write_message,
};
use lynx_browser_protocol::transport::Connection;

use crate::input;

/// What wakes the main loop.
pub enum Event {
    Command(ToHost),
    /// The engine wants a message-loop pass after this delay. It may ask from any thread.
    Pump(Duration),
    /// Lynx closed the connection, so there is nobody left to serve.
    LinkClosed,
}

/// Set once, before CEF starts, so callbacks on any thread can reach the main loop.
pub static EVENTS: OnceLock<Sender<Event>> = OnceLock::new();
static CONTEXT_READY: AtomicBool = AtomicBool::new(false);

const MIN_FRAME_RATE: u32 = 1;
const MAX_FRAME_RATE: u32 = 60;

pub fn context_ready() -> bool {
    CONTEXT_READY.load(Ordering::Acquire)
}

/// One page: a browser the engine draws off-screen, and what it needs to draw it.
struct Page {
    /// None until the engine has made the browser, and again once it is being closed.
    browser: Option<Browser>,
    /// The opaque profile key whose request context this page uses.
    profile_key: String,
    closing: bool,
    width: i32,
    height: i32,
    scale: f32,
    visible: bool,
    frame_rate: i32,
    /// Keeps the DevTools observer attached; dropping it would stop the answers.
    devtools: Option<Registration>,
}

impl Page {
    fn new(profile_key: String) -> Self {
        Self {
            browser: None,
            profile_key,
            closing: false,
            width: 800,
            height: 600,
            scale: 1.0,
            visible: true,
            frame_rate: MAX_FRAME_RATE as i32,
            devtools: None,
        }
    }
}

/// One isolated CEF request context, shared by the pages of the same profile key.
struct ContextEntry {
    context: RequestContext,
    pages: usize,
    temporary: bool,
}

#[derive(Default)]
struct State {
    pages: HashMap<PageId, Page>,
    /// The engine's own id for each browser, so a callback that only names the browser finds its page.
    by_browser: HashMap<i32, PageId>,
    /// Request contexts by opaque profile key. A context lives while at least one page uses it.
    contexts: HashMap<String, ContextEntry>,
    /// The CEF root cache folder; persistent profiles are its direct `<profile_key>` children.
    cache_root: Option<PathBuf>,
    /// The frame slots are shared by every page.
    pool: SlotPool,
    /// Pages whose frame was dropped for lack of a free slot; they paint again once one is back.
    starved: HashSet<PageId>,
    frames: Option<FrameBuffer>,
    link: Option<Connection>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// Never call CEF from inside `read`: the state is borrowed meanwhile.
fn with_state<T>(read: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|state| read(&mut state.borrow_mut()))
}

/// Gives the engine the way back to Lynx. Call once, before telling Lynx it is ready.
pub fn connect(frames: FrameBuffer, link: Connection, cache_root: PathBuf) {
    with_state(|state| {
        state.frames = Some(frames);
        state.link = Some(link);
        state.cache_root = Some(cache_root);
    });
}

fn emit(message: FromHost) {
    with_state(|state| {
        if let Some(link) = state.link.as_mut()
            && let Err(error) = write_message(link, &message)
        {
            eprintln!("lynx-browser-host: could not tell Lynx: {error}");
        }
    });
}

fn emit_page(page: PageId, event: PageEvent) {
    emit(FromHost::Page { page, event });
}

/// Tells Lynx the engine is up. Pages are made when Lynx asks for them.
pub fn announce_ready() {
    emit(FromHost::Ready);
}

fn browser_of(page: PageId) -> Option<Browser> {
    with_state(|state| state.pages.get(&page).and_then(|page| page.browser.clone()))
}

fn valid_profile_key(profile_key: &str) -> bool {
    profile_key.len() == 64
        && profile_key
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn path_string(path: &Path) -> CefString {
    CefString::from(path.to_string_lossy().as_ref())
}

fn ensure_plain_dir(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => Ok(()),
        Ok(_) => Err(format!("{} is not a plain directory", path.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::create_dir_all(path)
                .map_err(|error| format!("could not create {}: {error}", path.display()))?;
            match fs::symlink_metadata(path) {
                Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => Ok(()),
                _ => Err(format!("{} is not a plain directory", path.display())),
            }
        }
        Err(error) => Err(format!("could not inspect {}: {error}", path.display())),
    }
}

fn ensure_profile_dir(cache_root: &Path, profile_key: &str) -> Result<PathBuf, String> {
    if !valid_profile_key(profile_key) {
        return Err("the profile key is not a SHA-256 hex digest".to_owned());
    }
    if !cache_root.is_absolute() {
        return Err("the cache root is not an absolute path".to_owned());
    }
    ensure_plain_dir(cache_root)?;
    let profile_dir = cache_root.join(profile_key);
    if profile_dir.parent() != Some(cache_root) {
        return Err("the profile path escapes the cache root".to_owned());
    }
    ensure_plain_dir(&profile_dir)?;
    Ok(profile_dir)
}

fn acquire_context(profile_key: &str, temporary: bool) -> Result<RequestContext, String> {
    if !valid_profile_key(profile_key) {
        return Err("the profile key is not a SHA-256 hex digest".to_owned());
    }
    let existing = with_state(|state| -> Result<Option<RequestContext>, String> {
        match state.contexts.get(profile_key) {
            Some(entry) if entry.temporary != temporary => Err(
                "the profile key is already bound to another kind of request context".to_owned(),
            ),
            Some(entry) => Ok(Some(entry.context.clone())),
            None => Ok(None),
        }
    })?;
    if let Some(context) = existing {
        with_state(|state| {
            if let Some(entry) = state.contexts.get_mut(profile_key) {
                entry.pages += 1;
            }
        });
        return Ok(context);
    }
    let cache_root = if temporary {
        None
    } else {
        with_state(|state| state.cache_root.clone())
    };
    let settings = if temporary {
        RequestContextSettings::default()
    } else {
        let root = cache_root.ok_or_else(|| "the cache root is not set".to_owned())?;
        let profile_dir = ensure_profile_dir(&root, profile_key)?;
        RequestContextSettings {
            cache_path: path_string(&profile_dir),
            persist_session_cookies: 1,
            ..Default::default()
        }
    };
    let context = request_context_create_context(Some(&settings), None).ok_or_else(|| {
        format!("the engine could not create the request context for profile {profile_key}")
    })?;
    if context.is_global() != 0 {
        return Err("the engine returned the shared global request context".to_owned());
    }
    let cache_path = context.cache_path();
    let actual_cache = CefString::from(&cache_path).to_string();
    if temporary {
        if !actual_cache.is_empty() {
            return Err("a temporary profile got a persistent request context".to_owned());
        }
    } else if actual_cache.is_empty()
        || Path::new(&actual_cache)
            .file_name()
            .and_then(|name| name.to_str())
            != Some(profile_key)
    {
        return Err(format!(
            "the engine did not accept the profile cache path for {profile_key} ({actual_cache:?})"
        ));
    }
    let stored = context.clone();
    with_state(|state| {
        state.contexts.insert(
            profile_key.to_owned(),
            ContextEntry {
                context: stored,
                pages: 1,
                temporary,
            },
        );
    });
    Ok(context)
}

fn release_context(state: &mut State, profile_key: &str) -> Option<RequestContext> {
    let remove = match state.contexts.get_mut(profile_key) {
        Some(entry) => {
            entry.pages = entry.pages.saturating_sub(1);
            entry.pages == 0
        }
        None => false,
    };
    if remove {
        state
            .contexts
            .remove(profile_key)
            .map(|entry| entry.context)
    } else {
        None
    }
}

fn remove_page(state: &mut State, page: PageId) -> (Option<Page>, Option<RequestContext>) {
    let removed = state.pages.remove(&page);
    let released = removed
        .as_ref()
        .and_then(|entry| release_context(state, &entry.profile_key));
    (removed, released)
}

/// Makes one blank page. `PageCreated` goes out once the engine has it.
fn create_page(page: PageId, profile_key: String, temporary: bool) {
    if with_state(|state| state.pages.contains_key(&page)) {
        eprintln!("lynx-browser-host: page {page} already exists");
        return;
    }
    if !valid_profile_key(&profile_key) {
        eprintln!("lynx-browser-host: page {page} has an invalid profile key");
        emit(FromHost::PageClosed { page });
        return;
    }
    let mut context = match acquire_context(&profile_key, temporary) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("lynx-browser-host: page {page} has no request context: {error}");
            emit(FromHost::PageClosed { page });
            return;
        }
    };
    with_state(|state| {
        state.pages.insert(page, Page::new(profile_key));
    });
    let window = WindowInfo::default().set_as_windowless(Default::default());
    let settings = BrowserSettings {
        windowless_frame_rate: MAX_FRAME_RATE as i32,
        ..Default::default()
    };
    let mut client = HostClient::new(page);
    let url = CefString::from("about:blank");
    let answer = browser_host_create_browser(
        Some(&window),
        Some(&mut client),
        Some(&url),
        Some(&settings),
        None,
        Some(&mut context),
    );
    drop(context);
    if answer != 1 {
        eprintln!("lynx-browser-host: the engine refused to create page {page} ({answer})");
        let (removed, released) = with_state(|state| remove_page(state, page));
        drop(released);
        drop(removed);
        emit(FromHost::PageClosed { page });
    }
}

/// Closes a page. `PageClosed` goes out once the engine finished doing so.
fn close_page(page: PageId) {
    enum Step {
        Unknown,
        Closing,
        NotMadeYet,
        Close(Browser),
    }
    let (step, removed, released) = with_state(|state| {
        let step = match state.pages.get_mut(&page) {
            None => Step::Unknown,
            Some(entry) if entry.closing => Step::Closing,
            Some(entry) => match entry.browser.take() {
                Some(browser) => {
                    entry.closing = true;
                    Step::Close(browser)
                }
                None => Step::NotMadeYet,
            },
        };
        let (removed, released) = if matches!(&step, Step::NotMadeYet) {
            remove_page(state, page)
        } else {
            (None, None)
        };
        (step, removed, released)
    });
    drop(released);
    drop(removed);
    match step {
        Step::Closing => {}
        // Closing a page that is already gone is not an error; Lynx just wants to hear it is gone.
        Step::Unknown => emit(FromHost::PageClosed { page }),
        // The browser is still being made: it closes itself when `on_after_created` finds no page.
        Step::NotMadeYet => emit(FromHost::PageClosed { page }),
        Step::Close(browser) => {
            if let Some(host) = browser.host() {
                host.close_browser(1);
            }
        }
    }
}

/// Asks every page to close, for when the host quits.
pub fn close_all_pages() {
    let pages: Vec<PageId> = with_state(|state| state.pages.keys().copied().collect());
    for page in pages {
        close_page(page);
    }
}

/// True once no page is left, which is when `close_all_pages` is done.
pub fn pages_closed() -> bool {
    with_state(|state| state.pages.is_empty())
}

/// Releases any request contexts still held before CEF shuts down, so it can flush profile
/// preferences and cookies. Profiles on disk are never removed.
pub fn release_contexts() {
    crate::downloads::forget_all();
    let contexts: Vec<RequestContext> = with_state(|state| {
        state
            .contexts
            .drain()
            .map(|(_, entry)| entry.context)
            .collect()
    });
    drop(contexts);
}

/// Applies one command from Lynx.
pub fn handle(command: ToHost) {
    match command {
        ToHost::CreatePage {
            page,
            profile_key,
            temporary,
        } => create_page(page, profile_key, temporary),
        ToHost::ClosePage { page } => close_page(page),
        ToHost::FrameDone { slot } => release_slot(slot),
        ToHost::Page { page, command } => handle_page(page, command),
        ToHost::Shutdown => {}
    }
}

/// A slot is free again, so pages that went without a frame paint once more.
fn release_slot(slot: u8) {
    let starved: Vec<PageId> = with_state(|state| {
        if state.pool.release(usize::from(slot)) {
            state.starved.drain().collect()
        } else {
            Vec::new()
        }
    });
    for page in starved {
        if let Some(host) = browser_of(page).and_then(|browser| browser.host()) {
            host.invalidate(PaintElementType::VIEW);
        }
    }
}

fn command_description(command: &PageCommand) -> String {
    match command {
        PageCommand::Find { .. } => "Find { text: <redacted> }".to_owned(),
        PageCommand::ArmDownload { .. } => "ArmDownload { <redacted> }".to_owned(),
        PageCommand::CancelDownload { .. } => "CancelDownload { <redacted> }".to_owned(),
        _ => format!("{command:?}"),
    }
}

fn handle_page(page: PageId, command: PageCommand) {
    if let PageCommand::FrameRate { fps } = &command {
        let frame_rate = (*fps).clamp(MIN_FRAME_RATE, MAX_FRAME_RATE) as i32;
        let host = with_state(|state| {
            let Some(entry) = state.pages.get_mut(&page) else {
                return Err(());
            };
            entry.frame_rate = frame_rate;
            Ok(entry.browser.as_ref().and_then(|browser| browser.host()))
        });
        match host {
            Ok(Some(host)) => host.set_windowless_frame_rate(frame_rate),
            Ok(None) => {}
            Err(()) => eprintln!(
                "lynx-browser-host: page {page} cannot take a command: FrameRate ({frame_rate})"
            ),
        }
        return;
    }
    let Some(browser) = browser_of(page) else {
        eprintln!(
            "lynx-browser-host: page {page} cannot take a command: {}",
            command_description(&command)
        );
        return;
    };
    let Some(host) = browser.host() else { return };
    match command {
        PageCommand::Navigate { url } => {
            if let Some(frame) = browser.main_frame() {
                frame.load_url(Some(&CefString::from(url.as_str())));
            }
        }
        PageCommand::Reload { ignore_cache } => {
            if ignore_cache {
                browser.reload_ignore_cache();
            } else {
                browser.reload();
            }
        }
        PageCommand::Back => browser.go_back(),
        PageCommand::Forward => browser.go_forward(),
        PageCommand::Stop => browser.stop_load(),
        PageCommand::Resize {
            width,
            height,
            scale,
        } => {
            let visible = with_state(|state| {
                if let Some(page) = state.pages.get_mut(&page) {
                    page.width = width.max(1) as i32;
                    page.height = height.max(1) as i32;
                    page.scale = scale.max(1.0);
                    page.visible
                } else {
                    false
                }
            });
            host.notify_screen_info_changed();
            host.was_resized();
            if visible {
                host.invalidate(PaintElementType::VIEW);
            }
        }
        PageCommand::Visible { visible } => {
            with_state(|state| {
                if let Some(page) = state.pages.get_mut(&page) {
                    page.visible = visible;
                }
            });
            host.was_hidden(i32::from(!visible));
            if visible {
                host.invalidate(PaintElementType::VIEW);
            }
        }
        PageCommand::Find {
            text,
            forward,
            match_case,
            find_next,
        } => {
            let search = CefString::from(text.as_str());
            host.find(
                Some(&search),
                i32::from(forward),
                i32::from(match_case),
                i32::from(find_next),
            );
        }
        PageCommand::StopFind { clear_selection } => {
            host.stop_finding(i32::from(clear_selection));
        }
        PageCommand::SetZoom { percent } => {
            if percent.is_finite() {
                let percent = percent.clamp(25.0, 500.0);
                let zoom = (percent / 100.0).ln() / 1.2_f64.ln();
                host.set_zoom_level(zoom);
            }
        }
        PageCommand::SetMuted { muted } => host.set_audio_muted(i32::from(muted)),
        PageCommand::Focus { focused } => host.set_focus(i32::from(focused)),
        PageCommand::Cdp { id, method, params } => send_cdp(page, &host, id, &method, params),
        PageCommand::Edit { command } => edit(&browser, command),
        PageCommand::ArmDownload {
            token,
            file_name,
            directory,
            allowed_sites,
            max_bytes,
            timeout_ms,
        } => crate::downloads::arm(
            page,
            token,
            file_name,
            directory,
            allowed_sites,
            max_bytes,
            timeout_ms,
        ),
        PageCommand::CancelDownload { token } => crate::downloads::cancel(page, &token),
        input_command => input::apply(&host, input_command),
    }
}

/// Runs an editing action on the frame that has the focus, falling back to the main frame.
fn edit(browser: &Browser, command: EditCommand) {
    let Some(frame) = browser.focused_frame().or_else(|| browser.main_frame()) else {
        return;
    };
    match command {
        EditCommand::Undo => frame.undo(),
        EditCommand::Redo => frame.redo(),
        EditCommand::Cut => frame.cut(),
        EditCommand::Copy => frame.copy(),
        EditCommand::Paste => frame.paste(),
        EditCommand::SelectAll => frame.select_all(),
    }
}

/// Sends one DevTools call to the page; the answer comes back through [`HostDevTools`].
fn send_cdp(page: PageId, host: &BrowserHost, id: u32, method: &str, params: serde_json::Value) {
    let message = serde_json::json!({ "id": id, "method": method, "params": params });
    let accepted = serde_json::to_vec(&message)
        .is_ok_and(|bytes| host.send_dev_tools_message(Some(&bytes)) == 1);
    if !accepted {
        emit_page(
            page,
            PageEvent::CdpResult {
                id,
                ok: false,
                result: serde_json::json!({ "message": "the page refused the DevTools call" }),
            },
        );
    }
}

wrap_dev_tools_message_observer! {
    struct HostDevTools {
        page: PageId,
    }

    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(
            &self,
            _browser: Option<&mut Browser>,
            message_id: std::os::raw::c_int,
            success: std::os::raw::c_int,
            result: Option<&[u8]>,
        ) {
            let result = result
                .and_then(|bytes| serde_json::from_slice(bytes).ok())
                .unwrap_or(serde_json::Value::Null);
            emit_page(self.page, PageEvent::CdpResult {
                id: message_id.max(0) as u32,
                ok: success == 1,
                result,
            });
        }

        fn on_dev_tools_event(
            &self,
            _browser: Option<&mut Browser>,
            method: Option<&CefString>,
            params: Option<&[u8]>,
        ) {
            let Some(method) = method.map(|method| method.to_string()) else {
                return;
            };
            // Network and runtime events are many; only the few Lynx reads cross the socket.
            if !FORWARDED_EVENTS.contains(&method.as_str()) {
                return;
            }
            let params = params
                .and_then(|bytes| serde_json::from_slice(bytes).ok())
                .unwrap_or(serde_json::Value::Null);
            emit_page(self.page, PageEvent::CdpEvent { method, params });
        }

        fn on_dev_tools_agent_attached(&self, _browser: Option<&mut Browser>) {
            emit_page(self.page, PageEvent::DevToolsAttached);
        }
    }
}

/// The DevTools events that are passed on to Lynx.
const FORWARDED_EVENTS: &[&str] = &[
    "Runtime.consoleAPICalled",
    "Runtime.exceptionThrown",
    "Log.entryAdded",
    "Network.requestWillBeSent",
    "Network.responseReceived",
    "Network.loadingFinished",
    "Network.loadingFailed",
    "Page.frameNavigated",
];

/// Tells Lynx what the engine answered on its own, in words.
fn notice(page: PageId, kind: NoticeKind, text: String) {
    emit_page(page, PageEvent::Notice { kind, text });
}

/// A quoted, shortened copy of what a page wrote, for a notice.
fn quoted(text: Option<&CefString>) -> String {
    let text = text.map(|text| text.to_string()).unwrap_or_default();
    let mut short: String = text.chars().take(120).collect();
    if text.chars().count() > 120 {
        short.push('…');
    }
    format!("\"{short}\"")
}

wrap_jsdialog_handler! {
    struct HostJsDialog {
        page: PageId,
    }

    impl JsdialogHandler {
        // Nobody sits at this page to answer a dialog, and a page waiting on one would hang every
        // call after it. An alert is read and closed; a question gets the safe answer, no.
        fn on_jsdialog(
            &self,
            _browser: Option<&mut Browser>,
            _origin_url: Option<&CefString>,
            dialog_type: JsdialogType,
            message_text: Option<&CefString>,
            _default_prompt_text: Option<&CefString>,
            callback: Option<&mut JsdialogCallback>,
            _suppress_message: Option<&mut std::os::raw::c_int>,
        ) -> std::os::raw::c_int {
            let message = quoted(message_text);
            let (kind, accept) = if dialog_type == JsdialogType::ALERT {
                ("alert", true)
            } else if dialog_type == JsdialogType::CONFIRM {
                ("confirm", false)
            } else {
                ("prompt", false)
            };
            if let Some(callback) = callback {
                callback.cont(i32::from(accept), None);
            }
            let answer = if accept { "closed" } else { "answered no" };
            notice(
                self.page,
                NoticeKind::Dialog,
                format!("The page showed a {kind} {message}; Lynx {answer}."),
            );
            1
        }

        // Leaving a page is the agent's choice, so a "leave this page?" prompt lets it leave.
        fn on_before_unload_dialog(
            &self,
            _browser: Option<&mut Browser>,
            message_text: Option<&CefString>,
            _is_reload: std::os::raw::c_int,
            callback: Option<&mut JsdialogCallback>,
        ) -> std::os::raw::c_int {
            if let Some(callback) = callback {
                callback.cont(1, None);
            }
            notice(
                self.page,
                NoticeKind::Dialog,
                format!("The page asked to confirm leaving {}; Lynx let it leave.", quoted(message_text)),
            );
            1
        }
    }
}

wrap_permission_handler! {
    struct HostPermissions {
        page: PageId,
    }

    impl PermissionHandler {
        fn on_request_media_access_permission(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            requesting_origin: Option<&CefString>,
            _requested_permissions: u32,
            callback: Option<&mut MediaAccessCallback>,
        ) -> std::os::raw::c_int {
            if let Some(callback) = callback {
                callback.cancel();
            }
            notice(
                self.page,
                NoticeKind::Permission,
                format!("{} asked for the camera or microphone; Lynx refused.", quoted(requesting_origin)),
            );
            1
        }

        fn on_show_permission_prompt(
            &self,
            _browser: Option<&mut Browser>,
            _prompt_id: u64,
            requesting_origin: Option<&CefString>,
            _requested_permissions: u32,
            callback: Option<&mut PermissionPromptCallback>,
        ) -> std::os::raw::c_int {
            if let Some(callback) = callback {
                callback.cont(PermissionRequestResult::DENY);
            }
            notice(
                self.page,
                NoticeKind::Permission,
                format!("{} asked for a permission; Lynx refused.", quoted(requesting_origin)),
            );
            1
        }
    }
}

wrap_download_handler! {
    struct HostDownloads {
        page: PageId,
    }

    impl DownloadHandler {
        // Only a download armed by an explicit tool call may proceed; everything else is still
        // saved nowhere and reported to the person as blocked.
        fn can_download(
            &self,
            _browser: Option<&mut Browser>,
            url: Option<&CefString>,
            _request_method: Option<&CefString>,
        ) -> std::os::raw::c_int {
            let address = url.map(ToString::to_string).unwrap_or_default();
            if crate::downloads::can_download(self.page, &address) {
                return 1;
            }
            notice(
                self.page,
                NoticeKind::Download,
                format!("A download from {} was blocked.", quoted(url)),
            );
            0
        }

        fn on_before_download(
            &self,
            _browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            _suggested_name: Option<&CefString>,
            callback: Option<&mut BeforeDownloadCallback>,
        ) -> std::os::raw::c_int {
            let Some(item) = download_item else {
                return 1;
            };
            let item_id = item.id();
            let url = item.url();
            let original = item.original_url();
            crate::downloads::before_download(
                self.page,
                item_id,
                Some(&CefString::from(&url)),
                Some(&CefString::from(&original)),
                callback,
            );
            1
        }

        fn on_download_updated(
            &self,
            _browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            callback: Option<&mut DownloadItemCallback>,
        ) {
            let Some(item) = download_item else {
                return;
            };
            let item_id = item.id();
            let url = item.url();
            let original = item.original_url();
            crate::downloads::updated(
                self.page,
                item_id,
                Some(&CefString::from(&url)),
                Some(&CefString::from(&original)),
                item.received_bytes(),
                item.total_bytes(),
                item.is_complete() == 1,
                item.is_canceled() == 1,
                item.is_interrupted() == 1,
                callback,
            );
        }
    }
}

wrap_dialog_handler! {
    struct HostFileChooser {
        page: PageId,
    }

    impl DialogHandler {
        fn on_file_dialog(
            &self,
            _browser: Option<&mut Browser>,
            _mode: FileDialogMode,
            _title: Option<&CefString>,
            _default_file_path: Option<&CefString>,
            _accept_filters: Option<&mut CefStringList>,
            _accept_extensions: Option<&mut CefStringList>,
            _accept_descriptions: Option<&mut CefStringList>,
            callback: Option<&mut FileDialogCallback>,
        ) -> std::os::raw::c_int {
            if let Some(callback) = callback {
                callback.cancel();
            }
            notice(
                self.page,
                NoticeKind::FileChooser,
                "The page asked for a file; no file chooser is offered.".to_owned(),
            );
            1
        }
    }
}

wrap_context_menu_handler! {
    struct HostContextMenu {}

    impl ContextMenuHandler {
        // The native menu has nowhere to be drawn in an off-screen page.
        fn on_before_context_menu(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
        ) {
            if let Some(model) = model {
                model.clear();
            }
        }
    }
}

/// Linux with neither an X11 nor a Wayland display to open.
fn no_display(variable: impl Fn(&str) -> Option<OsString>) -> bool {
    cfg!(target_os = "linux")
        && ["DISPLAY", "WAYLAND_DISPLAY"]
            .into_iter()
            .all(|name| variable(name).is_none_or(|value| value.is_empty()))
}

wrap_app! {
    pub struct HostApp {}

    impl App {
        // A server has no X11 or Wayland to connect to, and every page is off-screen anyway.
        fn on_before_command_line_processing(
            &self,
            process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            let browser_process = process_type.is_none_or(|kind| kind.to_string().is_empty());
            if let Some(command_line) = command_line
                && browser_process
                && no_display(|name| std::env::var_os(name))
            {
                command_line.append_switch_with_value(
                    Some(&CefString::from("ozone-platform")),
                    Some(&CefString::from("headless")),
                );
                // The GPU process would look for an X display to draw with, and fail over and over.
                command_line.append_switch(Some(&CefString::from("disable-gpu")));
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(HostBrowserProcess::new())
        }
    }
}

wrap_browser_process_handler! {
    struct HostBrowserProcess {}

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            CONTEXT_READY.store(true, Ordering::Release);
        }

        fn on_schedule_message_pump_work(&self, delay_ms: i64) {
            if let Some(events) = EVENTS.get() {
                let delay = Duration::from_millis(delay_ms.max(0) as u64);
                let _ = events.send(Event::Pump(delay));
            }
        }
    }
}

wrap_life_span_handler! {
    struct HostLifeSpan {
        page: PageId,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else { return };
            let browser = browser.clone();
            let page = self.page;
            // Lynx closed the page while the engine was still making it.
            let Some(frame_rate) = with_state(|state| {
                state
                    .pages
                    .get(&page)
                    .map(|entry| entry.frame_rate)
            }) else {
                if let Some(host) = browser.host() {
                    host.close_browser(1);
                }
                return;
            };
            if let Some(host) = browser.host() {
                host.set_windowless_frame_rate(frame_rate);
            }
            let registration = browser.host().and_then(|host| {
                host.add_dev_tools_message_observer(Some(&mut HostDevTools::new(page)))
            });
            let identifier = browser.identifier();
            with_state(|state| {
                state.by_browser.insert(identifier, page);
                if let Some(entry) = state.pages.get_mut(&page) {
                    entry.browser = Some(browser);
                    entry.devtools = registration;
                }
            });
            emit(FromHost::PageCreated { page });
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            let identifier = browser.map(|browser| browser.identifier());
            let (page_id, removed, released) = with_state(|state| {
                let page_id = identifier
                    .and_then(|identifier| state.by_browser.remove(&identifier))
                    .unwrap_or(self.page);
                state.starved.remove(&page_id);
                let (removed, released) = remove_page(state, page_id);
                (page_id, removed, released)
            });
            crate::downloads::forget_page(page_id);
            drop(released);
            if removed.is_some() {
                emit(FromHost::PageClosed { page: page_id });
            }
            drop(removed);
        }

        // A window that would pop up has nowhere to be shown: load it in the page instead.
        fn on_before_popup(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: std::os::raw::c_int,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            _target_disposition: WindowOpenDisposition,
            _user_gesture: std::os::raw::c_int,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut std::os::raw::c_int>,
        ) -> std::os::raw::c_int {
            if let (Some(browser), Some(url)) = (browser, target_url)
                && let Some(frame) = browser.main_frame()
            {
                frame.load_url(Some(url));
                notice(
                    self.page,
                    NoticeKind::Popup,
                    format!("A new window to {} opened in this page.", quoted(Some(url))),
                );
            }
            1
        }
    }
}

wrap_display_handler! {
    struct HostDisplay {
        page: PageId,
    }

    impl DisplayHandler {
        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            if let Some(title) = title {
                emit_page(self.page, PageEvent::Title { title: title.to_string() });
            }
        }

        fn on_address_change(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            let main = frame.is_some_and(|frame| frame.is_main() == 1);
            if let (true, Some(url)) = (main, url) {
                emit_page(self.page, PageEvent::Address { url: url.to_string() });
            }
        }
    }
}

wrap_load_handler! {
    struct HostLoad {
        page: PageId,
    }

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            _browser: Option<&mut Browser>,
            is_loading: std::os::raw::c_int,
            can_go_back: std::os::raw::c_int,
            can_go_forward: std::os::raw::c_int,
        ) {
            emit_page(self.page, PageEvent::Loading {
                loading: is_loading == 1,
                can_go_back: can_go_back == 1,
                can_go_forward: can_go_forward == 1,
            });
        }

        fn on_load_error(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            error_code: Errorcode,
            error_text: Option<&CefString>,
            failed_url: Option<&CefString>,
        ) {
            let text = error_text.map(|text| text.to_string()).unwrap_or_default();
            let url = failed_url.map(|url| url.to_string()).unwrap_or_default();
            emit_page(self.page, PageEvent::LoadFailed {
                url,
                message: format!("{error_code:?} {text}").trim().to_owned(),
            });
        }
    }
}

wrap_render_handler! {
    struct HostRender {
        page: PageId,
    }

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            let (width, height) = with_state(|state| {
                state
                    .pages
                    .get(&self.page)
                    .map_or((800, 600), |page| (page.width, page.height))
            });
            if let Some(rect) = rect {
                *rect = Rect { x: 0, y: 0, width, height };
            }
        }

        fn screen_info(
            &self,
            _browser: Option<&mut Browser>,
            screen_info: Option<&mut ScreenInfo>,
        ) -> std::os::raw::c_int {
            let Some(info) = screen_info else {
                return 0;
            };
            let (width, height, scale) = with_state(|state| {
                state
                    .pages
                    .get(&self.page)
                    .map_or((800, 600, 1.0), |page| (page.width, page.height, page.scale))
            });
            info.device_scale_factor = scale;
            info.rect = Rect { x: 0, y: 0, width, height };
            info.available_rect = Rect { x: 0, y: 0, width, height };
            1
        }

        fn on_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty_rects: Option<&[Rect]>,
            buffer: *const u8,
            width: i32,
            height: i32,
        ) {
            // Popup widgets (an open <select>) are not composited into the view yet.
            if type_ != PaintElementType::VIEW || buffer.is_null() || width <= 0 || height <= 0 {
                return;
            }
            if width as u32 > MAX_WIDTH || height as u32 > MAX_HEIGHT {
                eprintln!("lynx-browser-host: a {width}x{height} view is larger than a frame slot");
                return;
            }
            let page = self.page;
            let length = width as usize * height as usize * 4;
            // SAFETY: CEF passes a BGRA buffer of width * height * 4 bytes, valid only during
            // this call; it is copied into shared memory before returning.
            let pixels = unsafe { std::slice::from_raw_parts(buffer, length) };
            let slot = with_state(|state| {
                let Some(slot) = state.pool.acquire() else {
                    // With no free slot the frame is dropped; `FrameDone` brings a repaint.
                    state.starved.insert(page);
                    return None;
                };
                let Some(frames) = state.frames.as_mut() else {
                    state.pool.release(slot);
                    return None;
                };
                match frames.write(slot, pixels) {
                    Ok(()) => Some(slot),
                    Err(error) => {
                        eprintln!("lynx-browser-host: frame not written: {error}");
                        state.pool.release(slot);
                        None
                    }
                }
            });
            if let Some(slot) = slot {
                emit_page(page, PageEvent::Frame {
                    slot: slot as u8,
                    width: width as u32,
                    height: height as u32,
                });
            }
        }
    }
}

wrap_client! {
    struct HostClient {
        page: PageId,
    }

    impl Client {
        fn render_handler(&self) -> Option<RenderHandler> {
            Some(HostRender::new(self.page))
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(HostDisplay::new(self.page))
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(HostLifeSpan::new(self.page))
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(HostLoad::new(self.page))
        }

        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            Some(HostJsDialog::new(self.page))
        }

        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(HostPermissions::new(self.page))
        }

        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(HostDownloads::new(self.page))
        }

        fn dialog_handler(&self) -> Option<DialogHandler> {
            Some(HostFileChooser::new(self.page))
        }

        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(HostContextMenu::new())
        }
    }
}

#[cfg(test)]
mod display_tests {
    use super::no_display;

    #[test]
    fn only_a_linux_without_any_display_goes_headless() {
        assert_eq!(no_display(|_| None), cfg!(target_os = "linux"));
        assert_eq!(no_display(|_| Some("".into())), cfg!(target_os = "linux"));
        assert!(!no_display(|name| (name == "DISPLAY").then(|| ":0".into())));
        assert!(!no_display(
            |name| (name == "WAYLAND_DISPLAY").then(|| "wayland-0".into())
        ));
    }
}
