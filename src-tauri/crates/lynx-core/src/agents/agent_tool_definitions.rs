//! The tools an agent sees: their names, what they say about themselves, and their arguments.
//! The `--mcp` process answers `tools/list` from here without the app running, so this file has
//! to stay free of anything that needs the engine.

use serde_json::{Value, json};

/// What the agent is told about the server as a whole, once, when it connects.
pub const INSTRUCTIONS: &str = "Controls the browser inside Lynx. The user watches the same pages live, so move at a pace they can follow. Open a page with browser_navigate, read it with browser_snapshot, and act on elements by the ref shown in the snapshot (for example e12). Refs stay valid while the element exists; take a new snapshot after the page changes. browser_list, browser_create and the browser_tab_* tools work on whole browsers and tabs; a page tool takes an optional tabId to act on a tab other than this session's own. Evaluating scripts, uploading files and downloading files are off unless the person turns each one on in Settings > Browser.";

/// The physical frame limit the engine accepts. They mirror `browser-protocol`'s frame buffer,
/// kept here so the catalog stays free of the engine.
const MAX_VIEWPORT_WIDTH: u32 = 4096;
const MAX_VIEWPORT_HEIGHT: u32 = 2560;
const MAX_DEVICE_SCALE: f64 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Snapshot,
    Navigate,
    History,
    Click,
    Type,
    PressKey,
    Scroll,
    Wait,
    Screenshot,
    SelectOption,
    Console,
    Network,
    List,
    Create,
    Close,
    TabList,
    TabCreate,
    TabClose,
    TabSelect,
    TabDuplicate,
    TabShare,
    TabRevoke,
    Hover,
    Drag,
    DoubleClick,
    RightClick,
    FillForm,
    Find,
    Upload,
    Download,
    Evaluate,
    Inspect,
    NetworkDetails,
    Performance,
    Viewport,
    ScreenshotElement,
}

const ALL: [Tool; 36] = [
    Tool::Snapshot,
    Tool::Navigate,
    Tool::History,
    Tool::Click,
    Tool::Type,
    Tool::PressKey,
    Tool::Scroll,
    Tool::Wait,
    Tool::Screenshot,
    Tool::SelectOption,
    Tool::Console,
    Tool::Network,
    Tool::List,
    Tool::Create,
    Tool::Close,
    Tool::TabList,
    Tool::TabCreate,
    Tool::TabClose,
    Tool::TabSelect,
    Tool::TabDuplicate,
    Tool::TabShare,
    Tool::TabRevoke,
    Tool::Hover,
    Tool::Drag,
    Tool::DoubleClick,
    Tool::RightClick,
    Tool::FillForm,
    Tool::Find,
    Tool::Upload,
    Tool::Download,
    Tool::Evaluate,
    Tool::Inspect,
    Tool::NetworkDetails,
    Tool::Performance,
    Tool::Viewport,
    Tool::ScreenshotElement,
];

impl Tool {
    pub fn from_name(name: &str) -> Option<Self> {
        ALL.into_iter().find(|tool| tool.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Snapshot => "browser_snapshot",
            Self::Navigate => "browser_navigate",
            Self::History => "browser_history",
            Self::Click => "browser_click",
            Self::Type => "browser_type",
            Self::PressKey => "browser_press_key",
            Self::Scroll => "browser_scroll",
            Self::Wait => "browser_wait",
            Self::Screenshot => "browser_screenshot",
            Self::SelectOption => "browser_select_option",
            Self::Console => "browser_console",
            Self::Network => "browser_network",
            Self::List => "browser_list",
            Self::Create => "browser_create",
            Self::Close => "browser_close",
            Self::TabList => "browser_tab_list",
            Self::TabCreate => "browser_tab_create",
            Self::TabClose => "browser_tab_close",
            Self::TabSelect => "browser_tab_select",
            Self::TabDuplicate => "browser_tab_duplicate",
            Self::TabShare => "browser_tab_share",
            Self::TabRevoke => "browser_tab_revoke",
            Self::Hover => "browser_hover",
            Self::Drag => "browser_drag",
            Self::DoubleClick => "browser_double_click",
            Self::RightClick => "browser_right_click",
            Self::FillForm => "browser_fill_form",
            Self::Find => "browser_find",
            Self::Upload => "browser_upload",
            Self::Download => "browser_download",
            Self::Evaluate => "browser_evaluate",
            Self::Inspect => "browser_inspect",
            Self::NetworkDetails => "browser_network_details",
            Self::Performance => "browser_performance",
            Self::Viewport => "browser_viewport",
            Self::ScreenshotElement => "browser_screenshot_element",
        }
    }

    /// Tools that work on whole browsers or tabs rather than on one page. The router sends them to
    /// the management side, which never guesses a page from a tab id.
    pub fn is_management(self) -> bool {
        matches!(
            self,
            Self::List
                | Self::Create
                | Self::Close
                | Self::TabList
                | Self::TabCreate
                | Self::TabClose
                | Self::TabSelect
                | Self::TabDuplicate
                | Self::TabShare
                | Self::TabRevoke
        )
    }

    /// Tools that change the page, a browser or a tab, as opposed to opening and reading them. The
    /// read-only mode refuses these, and the list advertises them as not read-only.
    /// `browser_evaluate` also needs its own opt-in, checked apart.
    pub fn interacts(self) -> bool {
        matches!(
            self,
            Self::Click
                | Self::Type
                | Self::PressKey
                | Self::SelectOption
                | Self::Drag
                | Self::DoubleClick
                | Self::RightClick
                | Self::FillForm
                | Self::Upload
                | Self::Download
                | Self::Evaluate
                | Self::Viewport
                | Self::Create
                | Self::Close
                | Self::TabCreate
                | Self::TabClose
                | Self::TabSelect
                | Self::TabDuplicate
                | Self::TabShare
                | Self::TabRevoke
        )
    }

    fn description(self) -> &'static str {
        match self {
            Self::Snapshot => {
                "Read the current page as text: headings, text, and the elements you can act on, each with a ref. Call this to see the page before acting."
            }
            Self::Navigate => {
                "Open a web address (http or https) and return a snapshot of the page. A bare host such as example.com is opened over https."
            }
            Self::History => {
                "Go back, go forward or reload the current page, and return a snapshot."
            }
            Self::Click => {
                "Click an element by its ref from the latest snapshot. Scrolls it into view first. If the click opens another page, the new snapshot comes back with the result."
            }
            Self::Type => {
                "Type text. With a ref, focuses that field first and replaces what it holds unless clear is false. Set submit to press Enter afterwards."
            }
            Self::PressKey => {
                "Press a key or a combination on the page, such as Enter, Tab, Escape, ArrowDown, PageDown or Shift+Tab."
            }
            Self::Scroll => {
                "Scroll the page, or bring an element into view. Returns how far down the page you are."
            }
            Self::Wait => {
                "Wait for a number of milliseconds, or until some text appears on the page. With neither, waits for the page to finish loading."
            }
            Self::Screenshot => {
                "Take a picture of what the page shows right now, the same pixels the user sees."
            }
            Self::SelectOption => {
                "Choose an option in a select element by its value or its visible label."
            }
            Self::Console => {
                "Read what the page wrote to its console since it loaded: errors, warnings and logs, with where in the code they came from. Uncaught exceptions are included. Use it to find out why a page misbehaves."
            }
            Self::Network => {
                "List the requests the page made since it loaded. By default only the ones that failed (a network error, or a status of 400 and up), with a count of the rest."
            }
            Self::List => {
                "List the browsers this session may use, with their instances, tabs and ownership, without opening or changing anything."
            }
            Self::Create => {
                "Open a new browser for this session, owned by the same worktree or bot, and select its first tab. Returns the new instance and its tab."
            }
            Self::Close => {
                "Close a browser this session owns, by its instanceId. Refused for a browser that belongs to another member or to the person."
            }
            Self::TabList => {
                "List the tabs of one browser, by its instanceId, with stable tab ids and which tab is selected and assigned to the agent."
            }
            Self::TabCreate => {
                "Open a new tab in a browser this session owns, optionally at a URL, and select it in its own browser without changing which page the person sees."
            }
            Self::TabClose => {
                "Close a tab this session owns, by its stable tabId. The person's own tabs and other members' tabs are refused."
            }
            Self::TabSelect => {
                "Select a tab this session owns inside its own browser, by its stable tabId, without changing which page the person sees."
            }
            Self::TabDuplicate => {
                "Duplicate a tab this session owns into a new tab of the same browser, by its stable tabId. The duplicate starts without a live page and without what the original held."
            }
            Self::TabShare => {
                "Share a tab with another member of this session's team, by tabId and memberId. Only an authorized orchestrator may share, and only with a real member of the same team."
            }
            Self::TabRevoke => {
                "Take back a tab shared with another member, by tabId and memberId. An authorization already revoked is not restored, and a member never keeps access after revoking, closing or the session ending."
            }
            Self::Hover => {
                "Move the pointer over an element without pressing, so hover-only menus and tooltips appear. Scrolls it into view first."
            }
            Self::Drag => {
                "Drag from one element to another with a real mouse button held down: press at fromRef, move, and release at toRef. Scrolls both into view first."
            }
            Self::DoubleClick => "Double-click an element by its ref. Scrolls it into view first.",
            Self::RightClick => {
                "Right-click an element by its ref to open its context menu. Scrolls it into view first."
            }
            Self::FillForm => {
                "Fill several form fields in one call, each by its ref, choosing options and checking boxes as needed. Validates every field before typing anything."
            }
            Self::Find => {
                "Find text in the visible text nodes of the page, optionally matching case or searching backwards. Selects and scrolls to the first match (or the last when backwards is set), and reports where it is and what surrounds it."
            }
            Self::Upload => {
                "Choose a file for a file input by its ref. The file must be a regular file inside this session's worktree, and the option is off until the person enables uploading in Settings > Browser."
            }
            Self::Download => {
                "Save the file behind a link or download button, by its ref, under a simple file name inside the download folder. The option is off until the person enables downloading in Settings > Browser."
            }
            Self::Evaluate => {
                "Run a JavaScript expression in the page and return its value. Off until the person enables evaluating scripts in Settings > Browser; it never exposes native objects or raw DevTools."
            }
            Self::Inspect => {
                "Show an element's DOM tag, attributes and key computed styles, by its ref, as text. Attributes that look like credentials or tokens are left out."
            }
            Self::NetworkDetails => {
                "Show the details of one request the page made, by the requestId browser_network listed, without headers or bodies that may hold credentials."
            }
            Self::Performance => {
                "Report the page's real performance timings: navigation, paint and resource counts measured by the engine."
            }
            Self::Viewport => {
                "Set the page's viewport size, and optionally its device scale factor, for this page only. The change stays in step with resizing the page's surface on the canvas."
            }
            Self::ScreenshotElement => {
                "Take a picture of one element, by its ref, cropped to that element, instead of the whole page."
            }
        }
    }

    fn input_schema(self) -> Value {
        let element = json!({ "type": "string", "description": "The ref of an element, from browser_snapshot." });
        match self {
            Self::Snapshot | Self::Screenshot | Self::Performance => page_schema(json!({}), &[]),
            Self::Navigate => page_schema(
                json!({ "url": { "type": "string", "description": "The address to open." } }),
                &["url"],
            ),
            Self::History => page_schema(
                json!({ "direction": { "type": "string", "enum": ["back", "forward", "reload"] } }),
                &["direction"],
            ),
            Self::Click => page_schema(
                json!({
                    "ref": element,
                    "double": { "type": "boolean", "description": "Double-click." },
                }),
                &["ref"],
            ),
            Self::Type => page_schema(
                json!({
                    "text": { "type": "string" },
                    "ref": element,
                    "clear": { "type": "boolean", "description": "Replace the field's current text. Defaults to true when a ref is given." },
                    "submit": { "type": "boolean", "description": "Press Enter after typing." },
                }),
                &["text"],
            ),
            Self::PressKey => page_schema(json!({ "key": { "type": "string" } }), &["key"]),
            Self::Scroll => page_schema(
                json!({
                    "direction": { "type": "string", "enum": ["down", "up", "left", "right"], "description": "Defaults to down." },
                    "amount": { "type": "integer", "description": "Pixels. Defaults to 600." },
                    "ref": element,
                }),
                &[],
            ),
            Self::Wait => page_schema(
                json!({
                    "ms": { "type": "integer", "description": "Milliseconds to wait, at most 10000." },
                    "text": { "type": "string", "description": "Wait until this text is on the page." },
                    "timeoutMs": { "type": "integer", "description": "Give up on the text after this long. Defaults to 10000, at most 30000." },
                }),
                &[],
            ),
            Self::Console => page_schema(
                json!({ "level": { "type": "string", "enum": ["error", "warning", "all"], "description": "The lowest level to show. Defaults to warning, which shows warnings and errors." } }),
                &[],
            ),
            Self::Network => page_schema(
                json!({ "all": { "type": "boolean", "description": "List every request, not only the failed ones." } }),
                &[],
            ),
            Self::SelectOption => page_schema(
                json!({
                    "ref": element,
                    "value": { "type": "string", "description": "The option's value or its visible text." },
                }),
                &["ref", "value"],
            ),
            Self::List => json!({ "type": "object", "properties": {} }),
            Self::Create => json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "A name for the new browser." },
                    "url": { "type": "string", "description": "An address to open in its first tab." },
                },
            }),
            Self::Close => json!({
                "type": "object",
                "properties": { "instanceId": instance_id() },
                "required": ["instanceId"],
            }),
            Self::TabList => json!({
                "type": "object",
                "properties": { "instanceId": instance_id() },
                "required": ["instanceId"],
            }),
            Self::TabCreate => json!({
                "type": "object",
                "properties": {
                    "instanceId": instance_id(),
                    "url": { "type": "string", "description": "An address to open in the new tab." },
                },
                "required": ["instanceId"],
            }),
            Self::TabClose | Self::TabSelect | Self::TabDuplicate => json!({
                "type": "object",
                "properties": { "tabId": tab_id() },
                "required": ["tabId"],
            }),
            Self::TabShare | Self::TabRevoke => json!({
                "type": "object",
                "properties": {
                    "tabId": tab_id(),
                    "memberId": { "type": "string", "description": "The id of a member of this session's team." },
                },
                "required": ["tabId", "memberId"],
            }),
            Self::Hover
            | Self::DoubleClick
            | Self::RightClick
            | Self::Inspect
            | Self::ScreenshotElement => page_schema(json!({ "ref": element }), &["ref"]),
            Self::Drag => page_schema(
                json!({
                    "fromRef": { "type": "string", "description": "The ref the drag starts on." },
                    "toRef": { "type": "string", "description": "The ref the drag ends on." },
                }),
                &["fromRef", "toRef"],
            ),
            Self::FillForm => page_schema(
                json!({
                    "fields": {
                        "type": "array",
                        "description": "The fields to fill, in order.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "ref": element,
                                "value": { "type": "string", "description": "The text, option label or checked state to set." },
                            },
                            "required": ["ref", "value"],
                        },
                    },
                }),
                &["fields"],
            ),
            Self::Find => page_schema(
                json!({
                    "text": { "type": "string", "description": "The text to find." },
                    "matchCase": { "type": "boolean", "description": "Match the case exactly." },
                    "backwards": { "type": "boolean", "description": "Search from the end of the page." },
                }),
                &["text"],
            ),
            Self::Upload => page_schema(
                json!({
                    "ref": element,
                    "path": { "type": "string", "description": "A file inside this session's worktree." },
                }),
                &["ref", "path"],
            ),
            Self::Download => page_schema(
                json!({
                    "ref": element,
                    "fileName": { "type": "string", "description": "A simple file name to save the download under." },
                }),
                &["ref", "fileName"],
            ),
            Self::Evaluate => page_schema(
                json!({ "expression": { "type": "string", "description": "A JavaScript expression to evaluate in the page." } }),
                &["expression"],
            ),
            Self::NetworkDetails => page_schema(
                json!({ "requestId": { "type": "string", "description": "The requestId browser_network listed." } }),
                &["requestId"],
            ),
            Self::Viewport => page_schema(
                json!({
                    "width": {
                        "type": "integer",
                        "minimum": 100,
                        "maximum": MAX_VIEWPORT_WIDTH,
                        "description": "The viewport width in pixels.",
                    },
                    "height": {
                        "type": "integer",
                        "minimum": 100,
                        "maximum": MAX_VIEWPORT_HEIGHT,
                        "description": "The viewport height in pixels.",
                    },
                    "deviceScaleFactor": {
                        "type": "number",
                        "minimum": 1.0,
                        "maximum": MAX_DEVICE_SCALE,
                        "description": "The device scale factor. Defaults to 1. Width and height times the factor must stay within the physical limit of 4096 by 2560 pixels.",
                    },
                }),
                &["width", "height"],
            ),
        }
    }
}

fn instance_id() -> Value {
    json!({ "type": "string", "description": "The id of a browser, from browser_list." })
}

fn tab_id() -> Value {
    json!({ "type": "string", "description": "The stable id of a tab, from browser_tab_list." })
}

/// A page tool's schema: its own properties plus the optional stable tab to act on.
fn page_schema(properties: Value, required: &[&str]) -> Value {
    let mut object = properties.as_object().cloned().unwrap_or_default();
    object.insert(
        "tabId".to_owned(),
        json!({ "type": "string", "description": "The stable id of the tab to act on, from browser_tab_list. Defaults to this session's agent tab." }),
    );
    let mut schema = json!({ "type": "object", "properties": Value::Object(object) });
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    schema
}

/// The `tools` array of an MCP `tools/list` answer.
pub fn list() -> Vec<Value> {
    ALL.into_iter()
        .map(|tool| {
            json!({
                "name": tool.name(),
                "description": tool.description(),
                "inputSchema": tool.input_schema(),
                "annotations": { "readOnlyHint": !tool.interacts(), "openWorldHint": true },
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_is_found_by_its_own_name() {
        for tool in ALL {
            assert_eq!(Tool::from_name(tool.name()), Some(tool));
        }
        assert_eq!(Tool::from_name("browser_evaluate"), Some(Tool::Evaluate));
        assert_eq!(Tool::from_name("browser_unknown"), None);
        assert_eq!(list().len(), 36);
    }

    #[test]
    fn every_listed_tool_has_an_object_schema_and_a_description() {
        for entry in list() {
            assert_eq!(entry["inputSchema"]["type"], "object");
            assert!(!entry["description"].as_str().unwrap_or_default().is_empty());
        }
    }

    #[test]
    fn page_tools_accept_optional_stable_tab_ids() {
        for tool in ALL.into_iter().filter(|tool| !tool.is_management()) {
            let schema = tool.input_schema();
            assert_eq!(schema["properties"]["tabId"]["type"], "string", "{tool:?}");
            assert!(
                !schema["required"]
                    .as_array()
                    .is_some_and(|keys| keys.contains(&json!("tabId")))
            );
        }
    }

    #[test]
    fn mutations_are_not_advertised_as_read_only() {
        for tool in [
            Tool::Click,
            Tool::Type,
            Tool::PressKey,
            Tool::SelectOption,
            Tool::Drag,
            Tool::DoubleClick,
            Tool::RightClick,
            Tool::FillForm,
            Tool::Upload,
            Tool::Download,
            Tool::Evaluate,
            Tool::Viewport,
            Tool::Create,
            Tool::Close,
            Tool::TabCreate,
            Tool::TabClose,
            Tool::TabSelect,
            Tool::TabDuplicate,
            Tool::TabShare,
            Tool::TabRevoke,
        ] {
            assert!(tool.interacts(), "{tool:?}");
        }
        for tool in [
            Tool::List,
            Tool::TabList,
            Tool::Snapshot,
            Tool::NetworkDetails,
            Tool::Inspect,
        ] {
            assert!(!tool.interacts(), "{tool:?}");
        }
    }
}
