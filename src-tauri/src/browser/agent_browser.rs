//! Runs an agent's browser tools on the page the user is looking at. The agent works through the
//! same engine and the same pixels as the user: clicks and keys go in as real input, and the
//! accessibility tree gives it the page as text. Nothing here opens a DevTools port or hands the
//! agent raw DevTools access.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use lynx_browser_protocol::message::{KeyKind, MouseButton, PageCommand, PageId, modifiers};
use serde_json::{Value, json};
use url::Url;

use super::agent_permissions::{AgentBrowserAccess, Refusal, site_allowed};
use super::agent_pointer::{Controller, CursorShape, Sweep};
use super::agent_tool_definitions::Tool;
use super::browser_error::BrowserError;
use super::browser_service::BrowserService;
use super::key_names;
use super::page_control::Holder;
use super::page_log::Level;
use super::page_owner::PageOwner;
use super::page_snapshot::{RefTable, render};
use super::web_address::normalize;

const CALL_TIMEOUT: Duration = Duration::from_secs(10);
const LOAD_TIMEOUT: Duration = Duration::from_secs(20);
const DEFAULT_SCROLL: i64 = 600;
const MAX_WAIT_MS: u64 = 10_000;
const MAX_WAIT_TEXT_MS: u64 = 30_000;
const POLL: Duration = Duration::from_millis(250);

/// The user's settings that bound what an agent may do. Read on every call, so a change in the
/// settings applies to the next tool call.
pub trait AgentBrowserPolicy: Send + Sync + 'static {
    fn access(&self) -> AgentBrowserAccess;
    fn allowed_sites(&self) -> Vec<String>;
}

/// Where the interface hears that an agent is using the browser, so it can show the page.
pub trait AgentBrowserActivity: Send + Sync + 'static {
    fn used(&self, agent: &str, page: PageId, tool: &str, summary: &str);
}

/// Who is calling: the terminal session, which agent it runs, and the name the person sees.
#[derive(Debug, Clone)]
pub struct Caller {
    pub session: String,
    /// The harness name (`claude`, `codex`...), which picks the mark drawn on the pointer.
    pub harness: String,
    /// "Claude Code", "Codex"...
    pub name: String,
}

/// What a tool hands back to the agent.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Text(String),
    Image { base64: String, mime: &'static str },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolOutput {
    pub content: Vec<Content>,
}

impl ToolOutput {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: vec![Content::Text(text.into())],
        }
    }

    /// The MCP `tools/call` result for this output.
    pub fn to_mcp(&self, is_error: bool) -> Value {
        let content: Vec<Value> = self
            .content
            .iter()
            .map(|part| match part {
                Content::Text(text) => json!({ "type": "text", "text": text }),
                Content::Image { base64, mime } => {
                    json!({ "type": "image", "data": base64, "mimeType": mime })
                }
            })
            .collect();
        json!({ "content": content, "isError": is_error })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ToolFailure {
    #[error("unknown tool {0}")]
    UnknownTool(String),
    #[error("{0}")]
    BadArguments(String),
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error("no element has the ref {0}; take a new snapshot")]
    UnknownRef(String),
    #[error("that element is gone or has nothing to click; take a new snapshot")]
    ElementGone,
    #[error("{0}")]
    Failed(String),
    #[error(transparent)]
    Browser(#[from] BrowserError),
}

pub struct AgentBrowser {
    service: Arc<BrowserService>,
    policy: Arc<dyn AgentBrowserPolicy>,
    activity: Arc<dyn AgentBrowserActivity>,
    /// The element refs each page's last snapshot handed out.
    pages: Mutex<HashMap<PageId, Arc<Mutex<RefTable>>>>,
}

impl AgentBrowser {
    pub fn new(
        service: Arc<BrowserService>,
        policy: Arc<dyn AgentBrowserPolicy>,
        activity: Arc<dyn AgentBrowserActivity>,
    ) -> Self {
        Self {
            service,
            policy,
            activity,
            pages: Mutex::new(HashMap::new()),
        }
    }

    /// Runs one tool for the agent that is calling, on the page its owner uses. Blocks while the
    /// page works, so call it off the async runtime.
    pub fn call(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        name: &str,
        arguments: &Value,
    ) -> Result<ToolOutput, ToolFailure> {
        let tool =
            Tool::from_name(name).ok_or_else(|| ToolFailure::UnknownTool(name.to_owned()))?;
        self.check_access(tool)?;
        let page = self.service.page_for(owner)?;
        self.run_under_turn(caller, page, tool, name, arguments, |_, _| Ok(()), |_| {})
    }

    /// Runs one tool on the page the caller names, under that page's turn lock. `before` runs under the same
    /// lock first, and may refuse: then the tool does not run. `after` runs under the lock too, with the
    /// outcome, so what a caller records about the call stays in step with the page.
    pub fn call_on_page(
        &self,
        caller: &Caller,
        page: PageId,
        name: &str,
        arguments: &Value,
        before: impl FnOnce(&BrowserService, PageId) -> Result<(), ToolFailure>,
        after: impl FnOnce(&Result<ToolOutput, ToolFailure>),
    ) -> Result<ToolOutput, ToolFailure> {
        let tool =
            Tool::from_name(name).ok_or_else(|| ToolFailure::UnknownTool(name.to_owned()))?;
        self.check_access(tool)?;
        self.run_under_turn(caller, page, tool, name, arguments, before, after)
    }

    /// The service the tools act through, for callers that resolve pages themselves.
    pub fn service(&self) -> &Arc<BrowserService> {
        &self.service
    }

    fn check_access(&self, tool: Tool) -> Result<(), ToolFailure> {
        match self.policy.access() {
            AgentBrowserAccess::Off => Err(Refusal::Off.into()),
            AgentBrowserAccess::ReadOnly if tool.interacts() => Err(Refusal::ReadOnly.into()),
            _ => Ok(()),
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "a tool call names its page, arguments and both checks"
    )]
    fn run_under_turn(
        &self,
        caller: &Caller,
        page: PageId,
        tool: Tool,
        name: &str,
        arguments: &Value,
        before: impl FnOnce(&BrowserService, PageId) -> Result<(), ToolFailure>,
        after: impl FnOnce(&Result<ToolOutput, ToolFailure>),
    ) -> Result<ToolOutput, ToolFailure> {
        // One tool at a time on a page: two agents sharing it must not interleave their clicks.
        let turn = self.service.turn_of(page).ok_or(BrowserError::NotRunning)?;
        let _turn = turn.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        before(&self.service, page)?;
        let call = PageCall {
            service: Arc::clone(&self.service),
            policy: Arc::clone(&self.policy),
            activity: Arc::clone(&self.activity),
            page,
            refs: self.refs_of(page),
        };
        let outcome = call.serve(caller, tool, name, arguments);
        after(&outcome);
        outcome
    }

    fn refs_of(&self, page: PageId) -> Arc<Mutex<RefTable>> {
        let mut pages = self
            .pages
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Arc::clone(pages.entry(page).or_default())
    }
}

/// One tool call, bound to the page it acts on.
struct PageCall {
    service: Arc<BrowserService>,
    policy: Arc<dyn AgentBrowserPolicy>,
    activity: Arc<dyn AgentBrowserActivity>,
    page: PageId,
    refs: Arc<Mutex<RefTable>>,
}

impl PageCall {
    fn serve(
        &self,
        caller: &Caller,
        tool: Tool,
        name: &str,
        arguments: &Value,
    ) -> Result<ToolOutput, ToolFailure> {
        // Checked while the turn is held: a take that started meanwhile has set the holder before
        // it waits, so the agent never acts on a tab the person is using.
        if self.service.holder_of(self.page) == Holder::Person {
            return Err(Refusal::PersonInControl.into());
        }
        // Once the person typed in, navigated or kept the page, the agent reads nothing from it. Only
        // a navigation to a page of its own choosing gives it back.
        if tool != Tool::Navigate && self.service.hides_values(self.page) {
            return Err(Refusal::TypedByPerson.into());
        }
        let label = self.describe(tool, arguments);
        self.service.set_page_working(self.page, true);
        self.service.agent_begins(
            self.page,
            &Controller {
                session: caller.session.clone(),
                harness: caller.harness.clone(),
            },
            // Moving to an element, typing, scrolling and choosing show themselves in the pointer.
            if shows_itself(tool) { "" } else { &label },
        );
        // The interface shows what an agent does on the page the person sees; an agent's own page
        // is not shown, so saying what it does there would be wrong.
        if self.service.is_shown(self.page) {
            self.activity.used(&caller.name, self.page, name, &label);
        }

        let returned = self
            .service
            .take_returned(self.page)
            .then(|| self.returned_notice());
        let mut output = self.run(tool, arguments);
        if let Some(notice) = returned {
            match &mut output {
                Ok(output) => output.content.insert(0, Content::Text(notice)),
                // A failed call still has to tell the agent why its refs are gone.
                Err(failure) => *failure = ToolFailure::Failed(format!("{notice}\n\n{failure}")),
            }
        }
        // What the engine answered by itself (a dialog, a refused permission) while this ran.
        let notices = self.service.log_of(self.page).take_notices();
        if let (Ok(output), false) = (&mut output, notices.is_empty()) {
            let list = notices
                .iter()
                .map(|notice| format!("- {notice}"))
                .collect::<Vec<_>>()
                .join("\n");
            output.content.push(Content::Text(format!(
                "Lynx handled these for the page:\n{list}"
            )));
        }
        // Whatever happened, the dots stop and the label stays as the last thing it did.
        self.service.agent_ends(self.page);
        self.service.set_page_working(self.page, false);
        output
    }

    fn run(&self, tool: Tool, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        Ok(match tool {
            Tool::Snapshot => {
                self.require_allowed_page()?;
                ToolOutput::text(self.snapshot()?)
            }
            Tool::Navigate => self.navigate(arguments)?,
            Tool::History => self.history(arguments)?,
            Tool::Click => self.click(arguments)?,
            Tool::Type => self.type_text(arguments)?,
            Tool::PressKey => self.press_key(arguments)?,
            Tool::Scroll => self.scroll(arguments)?,
            Tool::Wait => self.wait(arguments)?,
            Tool::Screenshot => self.screenshot()?,
            Tool::SelectOption => self.select_option(arguments)?,
            Tool::Console => self.console(arguments)?,
            Tool::Network => self.network(arguments)?,
        })
    }

    /// A short line for the person: what the agent is doing, naming the element by what the page
    /// calls it when that is known.
    fn describe(&self, tool: Tool, arguments: &Value) -> String {
        let detail = |key: &str| arguments.get(key).and_then(Value::as_str).unwrap_or("");
        let element = |key: &str| {
            let reference = detail(key);
            match self.refs().name_of(reference) {
                Some(name) => format!("\"{name}\""),
                None => reference.to_owned(),
            }
        };
        match tool {
            Tool::Snapshot => "Reading the page".to_owned(),
            Tool::Navigate => format!("Opening {}", short_address(detail("url"))),
            Tool::History => match detail("direction") {
                "back" => "Going back".to_owned(),
                "forward" => "Going forward".to_owned(),
                _ => "Reloading".to_owned(),
            },
            Tool::Click => format!("Clicking {}", element("ref")),
            Tool::Type if arguments.get("ref").is_some() => {
                format!("Typing in {}", element("ref"))
            }
            Tool::Type => "Typing".to_owned(),
            Tool::PressKey => format!("Pressing {}", detail("key")),
            Tool::Scroll if arguments.get("ref").is_some() => {
                format!("Scrolling to {}", element("ref"))
            }
            Tool::Scroll => format!(
                "Scrolling {}",
                arguments
                    .get("direction")
                    .and_then(Value::as_str)
                    .unwrap_or("down")
            ),
            Tool::Wait if arguments.get("text").is_some() => {
                format!("Waiting for \"{}\"", detail("text"))
            }
            Tool::Wait => "Waiting".to_owned(),
            Tool::Screenshot => "Taking a screenshot".to_owned(),
            Tool::SelectOption => format!("Choosing \"{}\"", detail("value")),
            Tool::Console => "Reading the console".to_owned(),
            Tool::Network => "Checking the network".to_owned(),
        }
    }

    fn refs(&self) -> MutexGuard<'_, RefTable> {
        self.refs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn cdp(&self, method: &str, params: Value) -> Result<Value, ToolFailure> {
        Ok(self.service.cdp(self.page, method, params, CALL_TIMEOUT)?)
    }

    /// The page the agent is on must be one it may use; a click can land on another site.
    fn require_allowed_page(&self) -> Result<(), ToolFailure> {
        let state = self.service.state_of(self.page);
        if site_allowed(&self.policy.allowed_sites(), &state.url) {
            return Ok(());
        }
        Err(Refusal::SiteNotAllowed(host_of(&state.url)).into())
    }

    /// After something that may have moved the page: if it landed on a site the agent may not
    /// use, the page is blanked and the agent told.
    fn leave_forbidden_site(&self) -> Result<(), ToolFailure> {
        let state = self.service.state_of(self.page);
        if site_allowed(&self.policy.allowed_sites(), &state.url) {
            return Ok(());
        }
        let _ = self.service.send(
            self.page,
            PageCommand::Navigate {
                url: "about:blank".to_owned(),
            },
        );
        Err(Refusal::SiteNotAllowed(host_of(&state.url)).into())
    }

    /// What the agent learns when the person gives the tab back: the refs it had are gone, and the
    /// page as it is now comes first, with the field values the person may have typed left out.
    fn returned_notice(&self) -> String {
        *self.refs() = RefTable::default();
        // What the person typed or navigated to is not read back, nor is the page they kept.
        if self.service.hides_values(self.page) {
            return "The person used this tab and gave it back, so the element refs from before are gone. You cannot read it now: navigate to a page of your own choosing to read again.".to_owned();
        }
        // The person may have navigated the tab to a site the agent may not use: then nothing of it
        // is read for the agent, the same as a snapshot would refuse.
        if self.require_allowed_page().is_err() {
            return "The person used this tab and gave it back, so the element refs from before are gone. The page is on a site you may not use, so it is not shown.".to_owned();
        }
        match self.snapshot() {
            Ok(page) => format!(
                "The person used this tab and gave it back, so the element refs from before are gone. The page now:\n\n{page}"
            ),
            Err(_) => "The person used this tab and gave it back, so the element refs from before are gone. Take a new snapshot before you act.".to_owned(),
        }
    }

    fn snapshot(&self) -> Result<String, ToolFailure> {
        // Every read of the page comes through here, so a navigation that did not load a new page
        // cannot read the one the person used.
        if self.service.hides_values(self.page) {
            return Err(Refusal::TypedByPerson.into());
        }
        let tree = self.cdp("Accessibility.getFullAXTree", json!({}))?;
        let state = self.service.state_of(self.page);
        let hide_values = self.service.hides_values(self.page);
        let body = render(&tree, &mut self.refs(), hide_values);
        // A form the person sent may have put what they typed in the address: it is left out.
        let url = if hide_values {
            address_without_query(&state.url)
        } else {
            state.url.clone()
        };
        let mut text = format!("Page: {}\nURL: {url}\n", state.title);
        if state.loading {
            text.push_str("(the page is still loading)\n");
        }
        if let Some(error) = &state.error {
            text.push_str(&format!("(the page failed to load: {error})\n"));
        }
        text.push('\n');
        text.push_str(if body.is_empty() {
            "(nothing to read yet)\n"
        } else {
            &body
        });
        Ok(text)
    }

    fn navigate(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        let address = normalize(&text_argument(arguments, "url")?)?;
        if !site_allowed(&self.policy.allowed_sites(), &address) {
            return Err(Refusal::SiteNotAllowed(host_of(&address)).into());
        }
        // The load this asks for is the agent's own: it is what clears what the person typed.
        let _load = self.service.agent_loading(self.page);
        let loads = self.service.loads_started(self.page);
        self.service
            .send(self.page, PageCommand::Navigate { url: address })?;
        self.service
            .wait_until_loaded(self.page, loads, LOAD_TIMEOUT);
        self.leave_forbidden_site()?;
        Ok(ToolOutput::text(self.snapshot()?))
    }

    fn history(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.require_allowed_page()?;
        let command = match text_argument(arguments, "direction")?.as_str() {
            "back" => PageCommand::Back,
            "forward" => PageCommand::Forward,
            "reload" => PageCommand::Reload {
                ignore_cache: false,
            },
            other => {
                return Err(ToolFailure::BadArguments(format!(
                    "direction must be back, forward or reload, not {other}"
                )));
            }
        };
        let loads = self.service.loads_started(self.page);
        self.service.send(self.page, command)?;
        self.service
            .wait_until_loaded(self.page, loads, LOAD_TIMEOUT);
        self.leave_forbidden_site()?;
        Ok(ToolOutput::text(self.snapshot()?))
    }

    fn click(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.require_allowed_page()?;
        let reference = text_argument(arguments, "ref")?;
        let node = self.node_of(&reference)?;
        let (x, y) = self.centre_of(node)?;
        let before = self.service.state_of(self.page);
        let loads = self.service.loads_started(self.page);

        self.service
            .send(self.page, PageCommand::Focus { focused: true })?;
        self.glide_to(x, y);
        self.service.agent_cursor(self.page, CursorShape::Arrow);
        self.service.agent_clicks(self.page);
        self.pointer_click(x, y, 1)?;
        if arguments.get("double").and_then(Value::as_bool) == Some(true) {
            self.pointer_click(x, y, 2)?;
        }
        self.service
            .wait_until_loaded(self.page, loads, LOAD_TIMEOUT);
        self.leave_forbidden_site()?;

        let after = self.service.state_of(self.page);
        let mut text = format!("Clicked {reference}.");
        if after.url != before.url || after.title != before.title {
            text.push_str(" The page changed:\n\n");
            text.push_str(&self.snapshot()?);
        }
        Ok(ToolOutput::text(text))
    }

    /// Moves the agent's visible pointer to a point of the page and waits for it to arrive.
    fn glide_to(&self, x: i32, y: i32) {
        self.service
            .agent_moves_to(self.page, (f64::from(x), f64::from(y)));
    }

    /// A pointer arrives before it presses, as a real one does; the page ignores a bare press.
    fn pointer_click(&self, x: i32, y: i32, clicks: u8) -> Result<(), ToolFailure> {
        self.service.send(
            self.page,
            PageCommand::MouseMove {
                x,
                y,
                modifiers: 0,
                leave: false,
            },
        )?;
        std::thread::sleep(Duration::from_millis(40));
        for pressed in [true, false] {
            self.service.send(
                self.page,
                PageCommand::MouseClick {
                    x,
                    y,
                    button: MouseButton::Left,
                    pressed,
                    clicks,
                    modifiers: 0,
                },
            )?;
        }
        std::thread::sleep(Duration::from_millis(60));
        Ok(())
    }

    fn type_text(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.require_allowed_page()?;
        let text = text_argument(arguments, "text")?;
        let reference = arguments.get("ref").and_then(Value::as_str);
        self.service
            .send(self.page, PageCommand::Focus { focused: true })?;
        if let Some(reference) = reference {
            let node = self.node_of(reference)?;
            // Show the pointer going to the field before anything is typed in it.
            if let Ok((x, y)) = self.centre_of(node) {
                self.glide_to(x, y);
                // Over a field the pointer is the text cursor.
                self.service.agent_cursor(self.page, CursorShape::IBeam);
            }
            self.cdp("DOM.focus", json!({ "backendNodeId": node }))
                .map_err(|_| ToolFailure::ElementGone)?;
            let clear = arguments.get("clear").and_then(Value::as_bool) != Some(false);
            if clear {
                self.call_on_node(node, SELECT_CONTENTS, &[])?;
            }
        }
        self.service.send(self.page, PageCommand::Text { text })?;
        if arguments.get("submit").and_then(Value::as_bool) == Some(true) {
            self.press(key_names::parse("Enter").ok_or_else(unknown_key)?)?;
        }
        std::thread::sleep(Duration::from_millis(80));
        Ok(ToolOutput::text("Typed."))
    }

    fn press_key(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.require_allowed_page()?;
        let spec = text_argument(arguments, "key")?;
        let key = key_names::parse(&spec).ok_or_else(|| {
            ToolFailure::BadArguments(format!(
                "{spec} is not a key Lynx knows; try Enter, Tab, Escape, an arrow, Home, End, PageUp, PageDown, F1-F12, a letter, or Shift/Control/Alt plus one of those"
            ))
        })?;
        self.service
            .send(self.page, PageCommand::Focus { focused: true })?;
        let loads = self.service.loads_started(self.page);
        self.press(key)?;
        self.service
            .wait_until_loaded(self.page, loads, LOAD_TIMEOUT);
        self.leave_forbidden_site()?;
        Ok(ToolOutput::text(format!("Pressed {spec}.")))
    }

    fn press(&self, key: key_names::KeyPress) -> Result<(), ToolFailure> {
        // A shortcut types nothing, so a held Control or Command drops the character.
        let shortcut = key.modifiers & (modifiers::CONTROL | modifiers::COMMAND) != 0;
        let character = if shortcut { 0 } else { key.character };
        self.service.send(
            self.page,
            PageCommand::Key {
                kind: KeyKind::Down,
                windows_code: key.windows_code,
                native_code: key.windows_code,
                modifiers: key.modifiers,
                character,
            },
        )?;
        self.service.send(
            self.page,
            PageCommand::Key {
                kind: KeyKind::Up,
                windows_code: key.windows_code,
                native_code: key.windows_code,
                modifiers: key.modifiers,
                character: 0,
            },
        )?;
        std::thread::sleep(Duration::from_millis(60));
        Ok(())
    }

    fn scroll(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.require_allowed_page()?;
        if let Some(reference) = arguments.get("ref").and_then(Value::as_str) {
            let node = self.node_of(reference)?;
            self.cdp(
                "DOM.scrollIntoViewIfNeeded",
                json!({ "backendNodeId": node }),
            )
            .map_err(|_| ToolFailure::ElementGone)?;
        } else {
            let amount = arguments
                .get("amount")
                .and_then(Value::as_i64)
                .unwrap_or(DEFAULT_SCROLL)
                .clamp(0, 20_000);
            let (dx, dy) = match arguments
                .get("direction")
                .and_then(Value::as_str)
                .unwrap_or("down")
            {
                "down" => (0, amount),
                "up" => (0, -amount),
                "right" => (amount, 0),
                "left" => (-amount, 0),
                other => {
                    return Err(ToolFailure::BadArguments(format!(
                        "direction must be down, up, left or right, not {other}"
                    )));
                }
            };
            self.service.agent_cursor(self.page, CursorShape::Arrow);
            self.service
                .agent_sweeps(self.page, Sweep::scrolling(dy >= 0));
            self.cdp(
                "Runtime.evaluate",
                json!({ "expression": format!("window.scrollBy({dx}, {dy})") }),
            )?;
        }
        std::thread::sleep(Duration::from_millis(120));
        let position = self.cdp(
            "Runtime.evaluate",
            json!({
                "expression": "JSON.stringify({ y: Math.round(scrollY), max: Math.max(0, Math.round(document.documentElement.scrollHeight - innerHeight)) })",
                "returnByValue": true,
            }),
        )?;
        let reading = position["result"]["value"]
            .as_str()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .unwrap_or(Value::Null);
        Ok(ToolOutput::text(format!(
            "Scrolled. The page is at {} of {} pixels.",
            reading["y"], reading["max"]
        )))
    }

    fn wait(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.require_allowed_page()?;
        if let Some(text) = arguments.get("text").and_then(Value::as_str) {
            let limit = arguments
                .get("timeoutMs")
                .and_then(Value::as_u64)
                .unwrap_or(MAX_WAIT_MS)
                .min(MAX_WAIT_TEXT_MS);
            let probe = format!(
                "document.body ? document.body.innerText.includes({}) : false",
                serde_json::to_string(text).unwrap_or_default()
            );
            let started = Instant::now();
            loop {
                let found = self.cdp(
                    "Runtime.evaluate",
                    json!({ "expression": probe, "returnByValue": true }),
                )?;
                if found["result"]["value"] == json!(true) {
                    return Ok(ToolOutput::text(format!("The text appeared: {text}")));
                }
                if started.elapsed() >= Duration::from_millis(limit) {
                    return Err(ToolFailure::Failed(format!(
                        "the text did not appear within {limit} ms: {text}"
                    )));
                }
                std::thread::sleep(POLL);
            }
        }
        if let Some(ms) = arguments.get("ms").and_then(Value::as_u64) {
            std::thread::sleep(Duration::from_millis(ms.min(MAX_WAIT_MS)));
            return Ok(ToolOutput::text("Waited."));
        }
        // Nothing to wait for in particular: let a load that is under way finish.
        self.service.wait_until_idle(self.page, LOAD_TIMEOUT);
        Ok(ToolOutput::text("The page is idle."))
    }

    fn screenshot(&self) -> Result<ToolOutput, ToolFailure> {
        self.require_allowed_page()?;
        // A picture shows what the person typed, which the snapshot leaves out: it waits for a load.
        if self.service.hides_values(self.page) {
            return Err(Refusal::TypedByPerson.into());
        }
        let shot = self.cdp("Page.captureScreenshot", json!({ "format": "png" }))?;
        let base64 = shot["data"]
            .as_str()
            .ok_or_else(|| ToolFailure::Failed("the page returned no picture".to_owned()))?
            .to_owned();
        let state = self.service.state_of(self.page);
        Ok(ToolOutput {
            content: vec![
                Content::Text(format!("{} ({})", state.title, state.url)),
                Content::Image {
                    base64,
                    mime: "image/png",
                },
            ],
        })
    }

    fn console(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.require_allowed_page()?;
        // The page may echo what the person typed into its log: no log until the agent loads it.
        if self.service.hides_values(self.page) {
            return Err(Refusal::TypedByPerson.into());
        }
        let minimum = match arguments.get("level").and_then(Value::as_str) {
            Some("error") => Level::Error,
            Some("all") => Level::Debug,
            Some("warning") | None => Level::Warning,
            Some(other) => {
                return Err(ToolFailure::BadArguments(format!(
                    "level must be error, warning or all, not {other}"
                )));
            }
        };
        Ok(ToolOutput::text(
            self.service.log_of(self.page).console_text(minimum, 100),
        ))
    }

    fn network(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.require_allowed_page()?;
        // A request may carry what the person typed in its address: no requests until a load.
        if self.service.hides_values(self.page) {
            return Err(Refusal::TypedByPerson.into());
        }
        let all = arguments.get("all").and_then(Value::as_bool) == Some(true);
        Ok(ToolOutput::text(
            self.service.log_of(self.page).network_text(all, 100),
        ))
    }

    fn select_option(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.require_allowed_page()?;
        let node = self.node_of(&text_argument(arguments, "ref")?)?;
        let wanted = text_argument(arguments, "value")?;
        if let Ok((x, y)) = self.centre_of(node) {
            self.glide_to(x, y);
            self.service.agent_cursor(self.page, CursorShape::Arrow);
            self.service.agent_clicks(self.page);
        }
        let chosen = self.call_on_node(node, CHOOSE_OPTION, &[json!({ "value": wanted })])?;
        match chosen.as_str() {
            Some(label) => Ok(ToolOutput::text(format!("Chose {label}."))),
            None => Err(ToolFailure::Failed(format!(
                "no option has the value or text {wanted}"
            ))),
        }
    }

    fn node_of(&self, reference: &str) -> Result<i64, ToolFailure> {
        self.refs()
            .node_of(reference)
            .ok_or_else(|| ToolFailure::UnknownRef(reference.to_owned()))
    }

    /// The middle of an element on screen, after scrolling it into view, in the view's pixels.
    fn centre_of(&self, node: i64) -> Result<(i32, i32), ToolFailure> {
        let target = json!({ "backendNodeId": node });
        self.cdp("DOM.scrollIntoViewIfNeeded", target.clone())
            .map_err(|_| ToolFailure::ElementGone)?;
        let model = self
            .cdp("DOM.getBoxModel", target)
            .map_err(|_| ToolFailure::ElementGone)?;
        let quad: Vec<f64> = model["model"]["content"]
            .as_array()
            .map(|points| points.iter().filter_map(Value::as_f64).collect())
            .unwrap_or_default();
        if quad.len() != 8 || model["model"]["width"].as_f64().unwrap_or(0.0) <= 0.0 {
            return Err(ToolFailure::ElementGone);
        }
        let x = quad.iter().step_by(2).sum::<f64>() / 4.0;
        let y = quad.iter().skip(1).step_by(2).sum::<f64>() / 4.0;
        #[allow(clippy::cast_possible_truncation)]
        Ok((x.round() as i32, y.round() as i32))
    }

    /// Calls a function with `this` set to a page node, and returns what it returned.
    fn call_on_node(
        &self,
        node: i64,
        function: &str,
        arguments: &[Value],
    ) -> Result<Value, ToolFailure> {
        let resolved = self
            .cdp("DOM.resolveNode", json!({ "backendNodeId": node }))
            .map_err(|_| ToolFailure::ElementGone)?;
        let object = resolved["object"]["objectId"]
            .as_str()
            .ok_or(ToolFailure::ElementGone)?;
        let answer = self.cdp(
            "Runtime.callFunctionOn",
            json!({
                "objectId": object,
                "functionDeclaration": function,
                "arguments": arguments,
                "returnByValue": true,
                "silent": true,
            }),
        )?;
        if let Some(details) = answer.get("exceptionDetails") {
            let message = details["exception"]["description"]
                .as_str()
                .or_else(|| details["text"].as_str())
                .unwrap_or("the page raised an error");
            return Err(ToolFailure::Failed(message.to_owned()));
        }
        Ok(answer["result"]["value"].clone())
    }
}

/// Selects what a field holds, so the next typing replaces it.
const SELECT_CONTENTS: &str = "function() { if (typeof this.select === 'function') { this.select(); } else if (this.isContentEditable) { const range = document.createRange(); range.selectNodeContents(this); const selection = getSelection(); selection.removeAllRanges(); selection.addRange(range); } }";

/// Picks the option of a `<select>` whose value or text matches, and tells the page it changed.
const CHOOSE_OPTION: &str = "function(wanted) { const option = [...this.options].find((o) => o.value === wanted || o.text.trim() === wanted); if (!option) return null; this.value = option.value; this.dispatchEvent(new Event('input', { bubbles: true })); this.dispatchEvent(new Event('change', { bubbles: true })); return option.text.trim(); }";

fn text_argument(arguments: &Value, name: &str) -> Result<String, ToolFailure> {
    arguments
        .get(name)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| ToolFailure::BadArguments(format!("{name} is required and must be text")))
}

fn unknown_key() -> ToolFailure {
    ToolFailure::Failed("that key is not known".to_owned())
}

fn host_of(address: &str) -> String {
    url::Url::parse(address)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| address.to_owned())
}

/// Tools whose action the pointer already shows, so it carries no label.
fn shows_itself(tool: Tool) -> bool {
    matches!(
        tool,
        Tool::Click | Tool::Type | Tool::Scroll | Tool::SelectOption
    )
}

/// An address as a person reads it: no scheme, no trailing slash.
fn short_address(address: &str) -> String {
    let bare = address
        .strip_prefix("https://")
        .or_else(|| address.strip_prefix("http://"))
        .unwrap_or(address);
    bare.trim_end_matches('/').to_owned()
}

/// The address the agent may read after the person typed in the page: no query and no fragment,
/// since a form they sent may have put what they typed there. Unreadable addresses show nothing.
fn address_without_query(address: &str) -> String {
    match Url::parse(address) {
        Ok(mut url) => {
            url.set_query(None);
            url.set_fragment(None);
            url.to_string()
        }
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::browser_service::{BrowserEvents, Frame, FrameSink};
    use super::super::browser_state::BrowserState;
    use super::*;

    struct Policy(AgentBrowserAccess, Vec<String>);

    impl AgentBrowserPolicy for Policy {
        fn access(&self) -> AgentBrowserAccess {
            self.0
        }
        fn allowed_sites(&self) -> Vec<String> {
            self.1.clone()
        }
    }

    struct Silent;

    impl AgentBrowserActivity for Silent {
        fn used(&self, _agent: &str, _page: PageId, _tool: &str, _summary: &str) {}
    }

    struct Nowhere;

    impl BrowserEvents for Nowhere {
        fn state_changed(&self, _state: &BrowserState) {}
    }

    impl FrameSink for Nowhere {
        fn frame(&self, _page: PageId, _frame: Frame) {}
    }

    fn owner() -> PageOwner {
        PageOwner::Bot { id: "test".into() }
    }

    /// The state of the page the agent works on, which is not the person's page.
    fn state_of_owner(service: &Arc<BrowserService>) -> BrowserState {
        service.state_of(service.page_for(&owner()).expect("the agent's page"))
    }

    fn caller() -> Caller {
        Caller {
            session: "s1".to_owned(),
            harness: "claude".to_owned(),
            name: "Claude Code".to_owned(),
        }
    }

    /// No engine lives here; these tests stop before one would start.
    fn service_without_engine() -> Arc<BrowserService> {
        Arc::new(BrowserService::new(
            std::env::temp_dir().join("lynx-no-engine"),
            Arc::new(Nowhere),
            Arc::new(Nowhere),
        ))
    }

    fn tools(access: AgentBrowserAccess) -> AgentBrowser {
        AgentBrowser::new(
            service_without_engine(),
            Arc::new(Policy(access, Vec::new())),
            Arc::new(Silent),
        )
    }

    #[test]
    fn a_browser_that_is_off_refuses_every_tool() {
        let error = tools(AgentBrowserAccess::Off)
            .call(&caller(), &owner(), "browser_snapshot", &json!({}))
            .unwrap_err();
        assert!(matches!(error, ToolFailure::Refused(Refusal::Off)));
    }

    #[test]
    fn read_only_refuses_what_touches_the_page_before_starting_anything() {
        let browser = tools(AgentBrowserAccess::ReadOnly);
        for tool in [
            "browser_click",
            "browser_type",
            "browser_press_key",
            "browser_select_option",
        ] {
            let error = browser
                .call(&caller(), &owner(), tool, &json!({}))
                .unwrap_err();
            assert!(
                matches!(error, ToolFailure::Refused(Refusal::ReadOnly)),
                "{tool}"
            );
        }
    }

    #[test]
    fn an_unknown_tool_is_named_in_the_error() {
        let error = tools(AgentBrowserAccess::Full)
            .call(&caller(), &owner(), "browser_evaluate", &json!({}))
            .unwrap_err();
        assert_eq!(error.to_string(), "unknown tool browser_evaluate");
    }

    #[test]
    fn a_result_is_shaped_the_way_mcp_wants_it() {
        let output = ToolOutput {
            content: vec![
                Content::Text("hi".into()),
                Content::Image {
                    base64: "AAAA".into(),
                    mime: "image/png",
                },
            ],
        };
        assert_eq!(
            output.to_mcp(false),
            json!({
                "content": [
                    { "type": "text", "text": "hi" },
                    { "type": "image", "data": "AAAA", "mimeType": "image/png" },
                ],
                "isError": false,
            })
        );
    }

    // Needs the engine installed under the real Lynx home (`bun run browser:engine`). Run with
    // `cargo test -p lynx-ide the_tools_drive_a_real_page -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the installed browser engine"]
    fn the_tools_drive_a_real_page() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::path::PathBuf;

        const FORM: &str = "<!doctype html><title>Form</title><body style='margin:0'>\
            <h1>Sign up</h1>\
            <label>Name <input id='name' aria-label='Name'></label>\
            <select id='plan' aria-label='Plan'><option value='free'>Free</option><option value='pro'>Pro plan</option></select>\
            <button id='send' onclick=\"document.title='sent:'+document.getElementById('name').value+':'+document.getElementById('plan').value\">Send</button>\
            <a href='/second'>Next page</a>\
            <a href='/download'>Get the file</a>\
            <button onclick=\"navigator.geolocation.getCurrentPosition(() => {}, () => {})\">Locate me</button>\
            <button onclick=\"document.getElementById('f').click()\">Pick a file</button>\
            <input id='f' type='file' style='display:none'>\
            <button id='del' onclick=\"document.title = confirm('Delete everything?') ? 'deleted' : 'kept'\">Delete</button>\
            <div style='height:3000px'>tall</div><p id='end'>The end</p>\
            <script>console.error('boom', 42); fetch('/missing.json');\
            setTimeout(() => { throw new Error('late failure'); }, 200);\
            setTimeout(() => { document.body.append('Loaded late'); }, 600);\
            document.addEventListener('keydown', e => { if (e.key === 'Escape') document.title = 'escaped'; });</script>";

        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in server.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut stream = stream;
                    let mut request = [0u8; 2048];
                    let read = stream.read(&mut request).unwrap_or(0);
                    let request = String::from_utf8_lossy(&request[..read]);
                    if request.starts_with("GET /missing.json") {
                        let _ = write!(
                            stream,
                            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        );
                        return;
                    }
                    if request.starts_with("GET /download") {
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=a.bin\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc"
                        );
                        return;
                    }
                    let body = if request.starts_with("GET /second") {
                        "<!doctype html><title>Second</title><h1>Second page</h1>"
                    } else {
                        FORM
                    };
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
        let service = Arc::new(BrowserService::new(
            home,
            Arc::new(Nowhere),
            Arc::new(Nowhere),
        ));
        service.set_default_size(800, 600, 1.0);
        let browser = AgentBrowser::new(
            Arc::clone(&service),
            Arc::new(Policy(AgentBrowserAccess::Full, Vec::new())),
            Arc::new(Silent),
        );
        let text_of = |output: &ToolOutput| match &output.content[0] {
            Content::Text(text) => text.clone(),
            Content::Image { .. } => panic!("expected text"),
        };
        let find_ref = |snapshot: &str, role: &str, name: &str| -> String {
            let line = snapshot
                .lines()
                .find(|line| line.contains(&format!("- {role} \"{name}\"")))
                .unwrap_or_else(|| panic!("no {role} {name} in:\n{snapshot}"));
            let start = line.find("[ref=").unwrap() + 5;
            line[start..].split(']').next().unwrap().to_owned()
        };

        fn again_for_delete(
            browser: &AgentBrowser,
            caller: &Caller,
            text_of: &dyn Fn(&ToolOutput) -> String,
        ) -> String {
            text_of(
                &browser
                    .call(caller, &owner(), "browser_snapshot", &json!({}))
                    .expect("snapshot"),
            )
        }

        let opened = browser
            .call(
                &caller(),
                &owner(),
                "browser_navigate",
                &json!({ "url": format!("127.0.0.1:{port}") }),
            )
            .expect("navigate");
        let snapshot = text_of(&opened);
        println!("{snapshot}");
        assert!(snapshot.contains("Page: Form"), "{snapshot}");
        assert!(snapshot.contains("heading \"Sign up\""));

        let name = find_ref(&snapshot, "textbox", "Name");
        let send = find_ref(&snapshot, "button", "Send");
        let plan = find_ref(&snapshot, "combobox", "Plan");

        browser
            .call(
                &caller(),
                &owner(),
                "browser_type",
                &json!({ "ref": name, "text": "Ana ção" }),
            )
            .expect("type");
        let chosen = browser
            .call(
                &caller(),
                &owner(),
                "browser_select_option",
                &json!({ "ref": plan, "value": "Pro plan" }),
            )
            .expect("select");
        assert_eq!(text_of(&chosen), "Chose Pro plan.");
        browser
            .call(
                &caller(),
                &owner(),
                "browser_click",
                &json!({ "ref": send }),
            )
            .expect("click");
        assert_eq!(state_of_owner(&service).title, "sent:Ana ção:pro");

        // Typing again replaces the text instead of appending.
        browser
            .call(
                &caller(),
                &owner(),
                "browser_type",
                &json!({ "ref": name, "text": "Bia" }),
            )
            .expect("retype");
        browser
            .call(
                &caller(),
                &owner(),
                "browser_click",
                &json!({ "ref": send }),
            )
            .expect("click again");
        assert_eq!(state_of_owner(&service).title, "sent:Bia:pro");

        // The console and the network show why a page misbehaves. The page has to finish first.
        browser
            .call(
                &caller(),
                &owner(),
                "browser_wait",
                &json!({ "text": "Loaded late" }),
            )
            .expect("the page finishes");
        let console = text_of(
            &browser
                .call(&caller(), &owner(), "browser_console", &json!({}))
                .expect("console"),
        );
        assert!(console.contains("[error] boom 42"), "{console}");
        assert!(
            console.contains("Uncaught Error: late failure"),
            "{console}"
        );
        // The response can land a moment after the page says it is done; ask until it has.
        let mut network = String::new();
        for _ in 0..30 {
            network = text_of(
                &browser
                    .call(&caller(), &owner(), "browser_network", &json!({}))
                    .expect("network"),
            );
            if network.contains("404 GET") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(network.contains("404 GET http://127.0.0.1"), "{network}");
        assert!(network.contains("/missing.json (fetch)"), "{network}");

        // A dialog nobody can answer is answered, and the agent is told.
        let delete = find_ref(
            &again_for_delete(&browser, &caller(), &text_of),
            "button",
            "Delete",
        );
        let deleted = browser
            .call(
                &caller(),
                &owner(),
                "browser_click",
                &json!({ "ref": delete }),
            )
            .expect("click delete");
        assert_eq!(state_of_owner(&service).title, "kept");
        let notes: String = deleted
            .content
            .iter()
            .filter_map(|part| match part {
                Content::Text(text) => Some(text.as_str()),
                Content::Image { .. } => None,
            })
            .collect();
        assert!(notes.contains("Lynx handled these"), "{notes}");
        assert!(notes.contains("confirm \"Delete everything?\""), "{notes}");

        // Downloads, permissions and file choosers are refused, and the agent hears about each.
        let notes_of = |output: &ToolOutput| -> String {
            output
                .content
                .iter()
                .filter_map(|part| match part {
                    Content::Text(text) => Some(text.as_str()),
                    Content::Image { .. } => None,
                })
                .collect()
        };
        let page = text_of(
            &browser
                .call(&caller(), &owner(), "browser_snapshot", &json!({}))
                .expect("snapshot"),
        );
        for (name, expected) in [
            ("Get the file", "download"),
            ("Locate me", "permission"),
            ("Pick a file", "no file chooser"),
        ] {
            let role = if name == "Get the file" {
                "link"
            } else {
                "button"
            };
            let target = find_ref(&page, role, name);
            let answer = browser
                .call(
                    &caller(),
                    &owner(),
                    "browser_click",
                    &json!({ "ref": target }),
                )
                .expect("click");
            // The refusal can land just after the click returns; the next result carries it.
            std::thread::sleep(std::time::Duration::from_millis(300));
            let late = browser
                .call(&caller(), &owner(), "browser_wait", &json!({ "ms": 50 }))
                .expect("wait");
            let said = format!("{} {}", notes_of(&answer), notes_of(&late)).to_lowercase();
            assert!(said.contains(expected), "{name}: {said}");
        }

        browser
            .call(
                &caller(),
                &owner(),
                "browser_press_key",
                &json!({ "key": "Escape" }),
            )
            .expect("press");
        assert_eq!(state_of_owner(&service).title, "escaped");

        let scrolled = text_of(
            &browser
                .call(
                    &caller(),
                    &owner(),
                    "browser_scroll",
                    &json!({ "direction": "down", "amount": 800 }),
                )
                .expect("scroll"),
        );
        assert!(scrolled.contains("at 800 of"), "{scrolled}");

        browser
            .call(
                &caller(),
                &owner(),
                "browser_wait",
                &json!({ "text": "Loaded late" }),
            )
            .expect("wait for text");
        assert!(
            browser
                .call(
                    &caller(),
                    &owner(),
                    "browser_wait",
                    &json!({ "text": "never there", "timeoutMs": 500 })
                )
                .is_err()
        );

        // The page may not be on screen when an agent first uses it; the tools still answer.
        service.set_visible(false);
        let shot = browser
            .call(&caller(), &owner(), "browser_screenshot", &json!({}))
            .expect("screenshot");
        service.set_visible(true);
        assert!(matches!(&shot.content[1], Content::Image { base64, .. } if base64.len() > 500));

        let again = text_of(
            &browser
                .call(&caller(), &owner(), "browser_snapshot", &json!({}))
                .expect("snapshot"),
        );
        let link = find_ref(&again, "link", "Next page");
        let followed = text_of(
            &browser
                .call(
                    &caller(),
                    &owner(),
                    "browser_click",
                    &json!({ "ref": link }),
                )
                .expect("follow the link"),
        );
        assert!(followed.contains("Page: Second"), "{followed}");
        let back = text_of(
            &browser
                .call(
                    &caller(),
                    &owner(),
                    "browser_history",
                    &json!({ "direction": "back" }),
                )
                .expect("back"),
        );
        assert!(back.contains("heading \"Sign up\""), "{back}");

        let stale = browser
            .call(
                &caller(),
                &owner(),
                "browser_click",
                &json!({ "ref": "e999" }),
            )
            .unwrap_err();
        assert!(matches!(stale, ToolFailure::UnknownRef(_)));

        // A site off the list is refused, and a click cannot carry the agent onto one.
        let walled = AgentBrowser::new(
            Arc::clone(&service),
            Arc::new(Policy(
                AgentBrowserAccess::Full,
                vec!["example.org".to_owned()],
            )),
            Arc::new(Silent),
        );
        let refused = walled
            .call(
                &caller(),
                &owner(),
                "browser_navigate",
                &json!({ "url": format!("127.0.0.1:{port}") }),
            )
            .unwrap_err();
        assert!(matches!(
            refused,
            ToolFailure::Refused(Refusal::SiteNotAllowed(_))
        ));
        let refused = walled
            .call(&caller(), &owner(), "browser_snapshot", &json!({}))
            .unwrap_err();
        assert!(matches!(
            refused,
            ToolFailure::Refused(Refusal::SiteNotAllowed(_))
        ));

        service.shutdown();
    }

    /// The agent's tab on `url`, as the engine would have made it, with no engine behind it.
    fn agent_tab(service: &BrowserService, url: &str) -> PageId {
        let page = service.put_test_page(owner(), url);
        service.assign_agent_page(page).unwrap();
        page
    }

    /// One call on `page` past the gate that `call` holds for it, with the sites the user allows.
    fn call_on(service: &Arc<BrowserService>, page: PageId, sites: Vec<String>) -> PageCall {
        PageCall {
            service: Arc::clone(service),
            policy: Arc::new(Policy(AgentBrowserAccess::Full, sites)),
            activity: Arc::new(Silent),
            page,
            refs: Arc::new(Mutex::new(RefTable::default())),
        }
    }

    const EVERY_TOOL: [&str; 12] = [
        "browser_snapshot",
        "browser_navigate",
        "browser_history",
        "browser_click",
        "browser_type",
        "browser_press_key",
        "browser_scroll",
        "browser_wait",
        "browser_screenshot",
        "browser_select_option",
        "browser_console",
        "browser_network",
    ];

    #[test]
    fn while_the_person_holds_the_tab_every_tool_is_refused() {
        let service = service_without_engine();
        let page = agent_tab(&service, "https://example.com/");
        service.take_control(page).unwrap();
        let call = call_on(&service, page, Vec::new());

        for name in EVERY_TOOL {
            let tool = Tool::from_name(name).unwrap();
            let error = call.serve(&caller(), tool, name, &json!({})).unwrap_err();
            assert!(
                matches!(error, ToolFailure::Refused(Refusal::PersonInControl)),
                "{name} answered {error}"
            );
        }
    }

    #[test]
    fn a_picture_waits_once_the_person_has_typed_in_the_tab() {
        let service = service_without_engine();
        let page = agent_tab(&service, "https://example.com/");
        // No engine runs here, so the text is not sent; it is still noted as typed.
        let _ = service.person_input(
            page,
            PageCommand::Text {
                text: "hunter2".to_owned(),
            },
        );

        let error = call_on(&service, page, Vec::new())
            .serve(
                &caller(),
                Tool::Screenshot,
                "browser_screenshot",
                &json!({}),
            )
            .unwrap_err();
        assert!(
            matches!(error, ToolFailure::Refused(Refusal::TypedByPerson)),
            "{error}"
        );
    }

    #[test]
    fn a_failed_call_after_the_tab_came_back_still_says_so() {
        let service = service_without_engine();
        let page = agent_tab(&service, "https://example.com/");
        service.take_control(page).unwrap();
        service.hand_back(page).unwrap();

        let error = call_on(&service, page, Vec::new())
            .serve(&caller(), Tool::Snapshot, "browser_snapshot", &json!({}))
            .unwrap_err();
        assert!(error.to_string().contains("gave it back"), "{error}");
    }

    #[test]
    fn a_tab_the_person_left_on_a_site_the_agent_may_not_use_is_not_read_back() {
        let service = service_without_engine();
        let page = agent_tab(&service, "https://bank.example/account");
        service.take_control(page).unwrap();
        service.hand_back(page).unwrap();

        let error = call_on(&service, page, vec!["example.com".to_owned()])
            .serve(&caller(), Tool::Snapshot, "browser_snapshot", &json!({}))
            .unwrap_err();
        let message = error.to_string();
        assert!(message.contains("may not use"), "{message}");
        assert!(!message.contains("The page now"), "{message}");
    }

    #[test]
    fn once_the_person_typed_no_picture_console_or_network_reaches_the_agent() {
        let service = service_without_engine();
        let page = agent_tab(&service, "https://example.com/");
        service.take_control(page).unwrap();
        let _ = service.person_input(
            page,
            PageCommand::Text {
                text: "hunter2".to_owned(),
            },
        );
        service.hand_back(page).unwrap();
        // The notice of the return is the first thing read; this checks the refusals after it.
        service.take_returned(page);

        for (name, tool) in [
            ("browser_screenshot", Tool::Screenshot),
            ("browser_console", Tool::Console),
            ("browser_network", Tool::Network),
        ] {
            let error = call_on(&service, page, Vec::new())
                .serve(&caller(), tool, name, &json!({}))
                .unwrap_err();
            assert!(
                matches!(error, ToolFailure::Refused(Refusal::TypedByPerson)),
                "{name} answered {error}"
            );
        }
    }

    #[test]
    fn the_address_the_agent_reads_has_no_query_or_fragment() {
        assert_eq!(
            address_without_query("https://example.com/search?q=secret#top"),
            "https://example.com/search"
        );
        assert_eq!(address_without_query("about:blank"), "about:blank");
        assert_eq!(address_without_query("not an address"), "");
    }

    #[test]
    fn once_the_person_used_the_page_the_agent_reads_and_acts_on_none_of_it() {
        let service = service_without_engine();
        let page = agent_tab(&service, "https://example.com/");
        service.take_control(page).unwrap();
        let _ = service.person_input(
            page,
            PageCommand::Text {
                text: "hunter2".to_owned(),
            },
        );
        service.hand_back(page).unwrap();
        service.take_returned(page);

        for (name, tool, arguments) in [
            ("browser_snapshot", Tool::Snapshot, json!({})),
            (
                "browser_history",
                Tool::History,
                json!({ "direction": "back" }),
            ),
            ("browser_click", Tool::Click, json!({ "ref": "e1" })),
            (
                "browser_scroll",
                Tool::Scroll,
                json!({ "direction": "down" }),
            ),
        ] {
            let error = call_on(&service, page, Vec::new())
                .serve(&caller(), tool, name, &arguments)
                .unwrap_err();
            assert!(
                matches!(error, ToolFailure::Refused(Refusal::TypedByPerson)),
                "{name} answered {error}"
            );
        }
    }

    #[test]
    fn navigating_to_a_page_of_its_own_choosing_is_not_refused_so_the_agent_can_leave_it() {
        let service = service_without_engine();
        let page = agent_tab(&service, "https://example.com/");
        service.take_control(page).unwrap();
        let _ = service.person_input(
            page,
            PageCommand::Text {
                text: "hunter2".to_owned(),
            },
        );
        service.hand_back(page).unwrap();
        service.take_returned(page);

        let error = call_on(&service, page, Vec::new())
            .serve(
                &caller(),
                Tool::Navigate,
                "browser_navigate",
                &json!({ "url": "https://example.org/" }),
            )
            .unwrap_err();
        assert!(
            !matches!(error, ToolFailure::Refused(Refusal::TypedByPerson)),
            "{error}"
        );
    }

    #[test]
    fn the_notice_of_a_return_does_not_read_a_page_the_person_used() {
        let service = service_without_engine();
        let page = agent_tab(&service, "https://example.com/");
        service.take_control(page).unwrap();
        let _ = service.person_input(
            page,
            PageCommand::Text {
                text: "hunter2".to_owned(),
            },
        );
        service.hand_back(page).unwrap();

        let error = call_on(&service, page, Vec::new())
            .serve(
                &caller(),
                Tool::Navigate,
                "browser_navigate",
                &json!({ "url": "https://example.org/" }),
            )
            .unwrap_err();
        let message = error.to_string();
        assert!(message.contains("cannot read it now"), "{message}");
        assert!(!message.contains("The page now"), "{message}");
    }
}
