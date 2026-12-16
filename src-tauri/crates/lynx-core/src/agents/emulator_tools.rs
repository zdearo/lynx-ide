//! Android emulator tools an agent calls through Lynx's CLI. The service and access checks live in
//! the app; this module only names the tools, their arguments and what they do.

use serde_json::{Value, json};

pub const PREFIX: &str = "emulator_";
pub const LIST: &str = "emulator_list";
pub const OPEN: &str = "emulator_open";
pub const SCREENSHOT: &str = "emulator_screenshot";
pub const INSPECT: &str = "emulator_inspect";
pub const TAP: &str = "emulator_tap";
pub const SWIPE: &str = "emulator_swipe";
pub const TYPE: &str = "emulator_type";
pub const KEY: &str = "emulator_key";
pub const INSTALL: &str = "emulator_install";
pub const LAUNCH: &str = "emulator_launch";
pub const LOGS: &str = "emulator_logs";
pub const CLOSE: &str = "emulator_close";
pub const SHARE: &str = "emulator_share";
pub const REVOKE: &str = "emulator_revoke";
pub const APPS: &str = "emulator_apps";
pub const CURRENT_APP: &str = "emulator_current_app";
pub const RESTART_APP: &str = "emulator_restart_app";
pub const FIND: &str = "emulator_find";
pub const CLICK: &str = "emulator_click";
pub const WAIT_FOR: &str = "emulator_wait_for";
pub const ASSERT: &str = "emulator_assert";
pub const REPORT: &str = "emulator_report";

/// What an agent is told about the Android emulator tools, in the skill and MCP instructions.
pub const INSTRUCTIONS: &str = "Controls the Android emulator attached to this agent's worktree (Android only; Apple devices are not supported). Start with emulator_list: it shows the sessions this authenticated session may use and free AVDs. Open or reuse your own emulator with emulator_open; an agent may use its own Lynx-started AVD within its worktree scope, and a Team orchestrator may share its own AVD session with another member using emulator_share and take it back with emulator_revoke (access is checked on every call; a shared member cannot close, share or revoke it). The visual link on the canvas is the only authorization for a manual or external session (a physical device, an emulator started outside Lynx, or a device attached for manual use): the link grants full control to the linked agent and removing the link revokes it. There are no access levels, modal prompts or pause, and several agents may be linked to the same session. An agent never authorizes itself; the person creates and removes the links. All coordinates are normalized 0..1 of the display (for example 0.5 is the middle). Read the screen with emulator_screenshot (the CLI saves the image to a file and prints its path) and emulator_inspect (UIAutomator hierarchy as JSON), then act with emulator_tap, emulator_swipe, emulator_type and emulator_key. Use emulator_apps to list installed apps, emulator_current_app to see the current app and emulator_restart_app to restart a package. emulator_find, emulator_click, emulator_wait_for and emulator_assert take an exact-match selector with at least one of text, resourceId, description or className, combined with AND; emulator_click refuses ambiguous matches, emulator_wait_for takes timeoutMs up to 30000, and emulator_assert checks existence (exists defaults to true). emulator_report builds a readable Markdown report with passed, failed or skipped steps and an optional PNG screenshot for evidence, and nothing is stored on the server. emulator_install only accepts an APK inside this worktree, and emulator_launch starts a package by name. emulator_logs reads a bounded logcat snapshot. emulator_close closes this session's own emulator. Bots, remote SSH terminals and other worktrees cannot use these tools.";

fn session_id_schema() -> Value {
    json!({
        "type": "string",
        "description": "The emulator session id from emulator_list. Defaults to this agent session's own emulator in the worktree."
    })
}

fn number_coordinate(description: &str) -> Value {
    json!({ "type": "number", "minimum": 0, "maximum": 1, "description": description })
}

fn selector_schema() -> Value {
    json!({
        "type": "object",
        "description": "Exact-match Android UI selector. Provide at least one field; all provided fields are combined with AND. text, resourceId, description and className are exact strings.",
        "properties": {
            "text": { "type": "string", "description": "Exact visible text." },
            "resourceId": { "type": "string", "description": "Exact Android resource id, such as com.example.app:id/button." },
            "description": { "type": "string", "description": "Exact content description." },
            "className": { "type": "string", "description": "Exact Android class name, such as android.widget.Button." }
        },
        "minProperties": 1,
        "additionalProperties": false
    })
}

fn definition(name: &str, description: &str, schema: Value, read_only: bool) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": schema,
        "annotations": { "readOnlyHint": read_only, "openWorldHint": false },
    })
}

pub fn definitions() -> Vec<Value> {
    vec![
        definition(
            LIST,
            "List the Android sessions this session may use and the free AVDs it may start in this worktree. Includes this session's own or shared managed sessions and manual or external sessions connected to this agent by a visual link on the canvas. Sessions this agent cannot access stay hidden. Each session shows owned, shared, linked and device state.",
            json!({ "type": "object", "properties": {} }),
            true,
        ),
        definition(
            OPEN,
            "Open or reuse an Android emulator session for this worktree. Without deviceId, reuses this session's own emulator or boots a free AVD. deviceId must be a free AVD from emulator_list; physical devices, externally started emulators and AVDs in use by another agent or worktree are refused.",
            json!({
                "type": "object",
                "properties": {
                    "deviceId": {
                        "type": "string",
                        "description": "A free AVD name from emulator_list. Omit to use this session's own emulator or a free AVD."
                    }
                }
            }),
            false,
        ),
        definition(
            SCREENSHOT,
            "Take a PNG screenshot of the emulator screen. The CLI saves it to a file and prints the path, like browser_screenshot; the result also includes the image.",
            json!({ "type": "object", "properties": { "sessionId": session_id_schema() } }),
            true,
        ),
        definition(
            INSPECT,
            "Read the current Android UI hierarchy with UIAutomator as JSON: class, text, resource id, content description, package, clickable/enabled/focused/scrollable flags and pixel bounds for each node.",
            json!({ "type": "object", "properties": { "sessionId": session_id_schema() } }),
            true,
        ),
        definition(
            TAP,
            "Tap the emulator display at normalized coordinates (0..1 of width and height; 0.5, 0.5 is the center).",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": session_id_schema(),
                    "x": number_coordinate("Horizontal position, 0 at the left and 1 at the right."),
                    "y": number_coordinate("Vertical position, 0 at the top and 1 at the bottom.")
                },
                "required": ["x", "y"]
            }),
            false,
        ),
        definition(
            SWIPE,
            "Swipe on the emulator display between two normalized points (0..1). durationMs defaults to 300 and is clamped to 1..10000.",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": session_id_schema(),
                    "fromX": number_coordinate("Starting horizontal position."),
                    "fromY": number_coordinate("Starting vertical position."),
                    "toX": number_coordinate("Ending horizontal position."),
                    "toY": number_coordinate("Ending vertical position."),
                    "durationMs": { "type": "integer", "minimum": 1, "maximum": 10000, "description": "Gesture duration in milliseconds. Defaults to 300." }
                },
                "required": ["fromX", "fromY", "toX", "toY"]
            }),
            false,
        ),
        definition(
            TYPE,
            "Type printable US ASCII text into the focused field on the emulator. Newlines, carriage returns and tabs are sent as key events; other control or non-ASCII characters are refused.",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": session_id_schema(),
                    "text": { "type": "string", "description": "The text to type." }
                },
                "required": ["text"]
            }),
            false,
        ),
        definition(
            KEY,
            "Press a keyboard key (for example Enter, Escape, Tab, Backspace, ArrowDown, a single letter or digit) with optional modifiers, or an Android hardware button instead. Pass either key or button, not both.",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": session_id_schema(),
                    "key": { "type": "string", "description": "A key name or Android keycode." },
                    "code": { "type": "string", "description": "A fallback key name or keycode." },
                    "shift": { "type": "boolean" },
                    "control": { "type": "boolean" },
                    "alt": { "type": "boolean" },
                    "meta": { "type": "boolean" },
                    "button": {
                        "type": "string",
                        "enum": ["home", "back", "recents", "power", "volumeUp", "volumeDown"],
                        "description": "An Android hardware button instead of a key."
                    }
                }
            }),
            false,
        ),
        definition(
            INSTALL,
            "Install an APK on the emulator. path is relative to the worktree root and must resolve to a regular .apk file inside this worktree; paths with .., absolute paths and symlinks leaving the worktree are refused.",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": session_id_schema(),
                    "path": { "type": "string", "description": "APK path inside this worktree, relative to its root." },
                    "reinstall": { "type": "boolean", "description": "Replace an already installed app (-r)." }
                },
                "required": ["path"]
            }),
            false,
        ),
        definition(
            LAUNCH,
            "Launch an Android app by package name, optionally with an explicit activity (package/activity).",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": session_id_schema(),
                    "package": { "type": "string", "description": "Android package name, such as com.example.app." },
                    "activity": { "type": "string", "description": "Optional activity name, such as .MainActivity." }
                },
                "required": ["package"]
            }),
            false,
        ),
        definition(
            LOGS,
            "Read a bounded logcat snapshot from the emulator (default 100 lines, at most 2000) with optional logcat filters such as ActivityManager:I.",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": session_id_schema(),
                    "lines": { "type": "integer", "minimum": 1, "maximum": 2000, "description": "Number of trailing log lines. Defaults to 100." },
                    "filters": {
                        "type": "array",
                        "maxItems": 16,
                        "items": { "type": "string" },
                        "description": "Optional logcat filters, at most 16."
                    }
                }
            }),
            true,
        ),
        definition(
            CLOSE,
            "Close an emulator session this session opened. The emulator itself is shut down only when Lynx started it for this worktree and no other session is using it; shared sessions and the user's sessions cannot be closed by another session.",
            json!({ "type": "object", "properties": { "sessionId": session_id_schema() } }),
            false,
        ),
        definition(
            SHARE,
            "Share an emulator session this session opened with another member of the same worktree's Team. Only a live orchestrator member may call it, and the share follows the member's current terminal session.",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": { "type": "string", "description": "The emulator session id from emulator_list." },
                    "memberId": { "type": "string", "description": "The id of a member of this worktree's team." }
                },
                "required": ["sessionId", "memberId"]
            }),
            false,
        ),
        definition(
            REVOKE,
            "Take back an emulator session share from a member of the same worktree's Team. Only a live orchestrator member may call it; access is rechecked on every later call and a revoked share is never restored.",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": { "type": "string", "description": "The emulator session id from emulator_list." },
                    "memberId": { "type": "string", "description": "The member whose share is being revoked." }
                },
                "required": ["sessionId", "memberId"]
            }),
            false,
        ),
        definition(
            APPS,
            "List the Android apps installed on the emulator. Use emulator_apps to find a package for emulator_restart_app or emulator_launch.",
            json!({ "type": "object", "properties": { "sessionId": session_id_schema() } }),
            true,
        ),
        definition(
            CURRENT_APP,
            "Show the Android app currently in the foreground on the emulator.",
            json!({ "type": "object", "properties": { "sessionId": session_id_schema() } }),
            true,
        ),
        definition(
            RESTART_APP,
            "Force-stop and relaunch an Android app by package name. Use emulator_apps to find a package name.",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": session_id_schema(),
                    "package": { "type": "string", "description": "Android package name, such as com.example.app." }
                },
                "required": ["package"]
            }),
            false,
        ),
        definition(
            FIND,
            "Find Android UI elements matching an exact-match selector. At least one of text, resourceId, description or className is required, and all provided fields are combined with AND. Returns every matching element with its details and bounds.",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": session_id_schema(),
                    "selector": selector_schema()
                },
                "required": ["selector"]
            }),
            true,
        ),
        definition(
            CLICK,
            "Click the single Android UI element matching an exact-match selector. At least one of text, resourceId, description or className is required, and all provided fields are combined with AND. Refuses a selector that matches no element or more than one element (ambiguity); use emulator_find to narrow it first.",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": session_id_schema(),
                    "selector": selector_schema()
                },
                "required": ["selector"]
            }),
            false,
        ),
        definition(
            WAIT_FOR,
            "Wait until an Android UI element matching an exact-match selector appears. At least one of text, resourceId, description or className is required, and all provided fields are combined with AND. timeoutMs is optional and at most 30000 milliseconds.",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": session_id_schema(),
                    "selector": selector_schema(),
                    "timeoutMs": { "type": "integer", "minimum": 1, "maximum": 30000, "description": "Maximum wait in milliseconds, up to 30000." }
                },
                "required": ["selector"]
            }),
            true,
        ),
        definition(
            ASSERT,
            "Assert whether an Android UI element matching an exact-match selector exists. At least one of text, resourceId, description or className is required, and all provided fields are combined with AND. exists defaults to true; set it to false to assert that no element matches.",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": session_id_schema(),
                    "selector": selector_schema(),
                    "exists": { "type": "boolean", "default": true, "description": "When true, assert the selector matches; when false, assert it matches nothing." }
                },
                "required": ["selector"]
            }),
            true,
        ),
        definition(
            REPORT,
            "Build a readable Markdown test report from a title and ordered steps, each passed, failed or skipped, with optional screenshot evidence. Returns the Markdown and, when screenshot is true, a PNG screenshot as an image in the CLI response (the CLI saves it to a file and prints its path). Nothing is stored on the server.",
            json!({
                "type": "object",
                "properties": {
                    "sessionId": session_id_schema(),
                    "title": { "type": "string", "description": "Report title." },
                    "steps": {
                        "type": "array",
                        "description": "Ordered report steps.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string", "description": "Step name." },
                                "status": { "type": "string", "enum": ["passed", "failed", "skipped"], "description": "Step outcome." },
                                "detail": { "type": "string", "description": "Optional step detail." }
                            },
                            "required": ["name", "status"],
                            "additionalProperties": false
                        }
                    },
                    "screenshot": { "type": "boolean", "default": false, "description": "When true, include a PNG screenshot of the emulator for evidence." }
                },
                "required": ["title", "steps"]
            }),
            true,
        ),
    ]
}
