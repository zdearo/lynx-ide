//! Automation helpers layered on the emulator tool bridge: installed app discovery, foreground
//! app inspection, selector-based UI actions and Markdown evidence reports.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use lynx_core::agents::emulator_tools as tools;
use serde_json::{Map, Value, json};
use tauri::Runtime;

use super::{
    EmulatorToolBridge, Reply, SessionAction, emulator_error, optional_bool, optional_string,
    optional_u32, required_string,
};
use crate::emulator::capabilities;
use crate::emulator::error::EmulatorError;
use crate::emulator::input::{self, ScreenSize};
use crate::emulator::types::{
    EmulatorAccessibilityBounds, EmulatorAccessibilityNode, EmulatorInput, EmulatorSession,
};

const WAIT_POLL_INTERVAL: Duration = Duration::from_millis(250);
const DEFAULT_WAIT_TIMEOUT_MS: u32 = 5_000;
const MAX_WAIT_TIMEOUT_MS: u32 = 30_000;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Selector {
    text: Option<String>,
    resource_id: Option<String>,
    description: Option<String>,
    class_name: Option<String>,
}

impl Selector {
    fn parse(arguments: &Value) -> Result<Self, String> {
        let value = arguments
            .get("selector")
            .ok_or_else(|| "selector is required".to_owned())?;
        let object = value
            .as_object()
            .ok_or_else(|| "selector must be an object".to_owned())?;
        if object.is_empty() {
            return Err(
                "selector must include at least one of text, resourceId, description or className"
                    .to_owned(),
            );
        }
        let mut selector = Self {
            text: None,
            resource_id: None,
            description: None,
            class_name: None,
        };
        for (key, raw) in object {
            let target = match key.as_str() {
                "text" => &mut selector.text,
                "resourceId" => &mut selector.resource_id,
                "description" => &mut selector.description,
                "className" => &mut selector.class_name,
                other => {
                    return Err(format!(
                        "unknown selector field {other}; use text, resourceId, description or className"
                    ));
                }
            };
            let text = raw
                .as_str()
                .ok_or_else(|| format!("selector.{key} must be a string"))?;
            if text.is_empty() {
                return Err(format!("selector.{key} cannot be empty"));
            }
            *target = Some(text.to_owned());
        }
        Ok(selector)
    }

    fn matches(&self, node: &EmulatorAccessibilityNode) -> bool {
        self.text
            .as_deref()
            .is_none_or(|value| node.text.as_deref() == Some(value))
            && self
                .resource_id
                .as_deref()
                .is_none_or(|value| node.resource_id.as_deref() == Some(value))
            && self
                .description
                .as_deref()
                .is_none_or(|value| node.content_desc.as_deref() == Some(value))
            && self
                .class_name
                .as_deref()
                .is_none_or(|value| node.class_name.as_deref() == Some(value))
    }

    fn to_json(&self) -> Value {
        let mut object = Map::new();
        if let Some(value) = &self.text {
            object.insert("text".to_owned(), json!(value));
        }
        if let Some(value) = &self.resource_id {
            object.insert("resourceId".to_owned(), json!(value));
        }
        if let Some(value) = &self.description {
            object.insert("description".to_owned(), json!(value));
        }
        if let Some(value) = &self.class_name {
            object.insert("className".to_owned(), json!(value));
        }
        Value::Object(object)
    }

    fn describe(&self) -> String {
        let mut parts = Vec::new();
        if let Some(value) = &self.text {
            parts.push(format!("text={value:?}"));
        }
        if let Some(value) = &self.resource_id {
            parts.push(format!("resourceId={value:?}"));
        }
        if let Some(value) = &self.description {
            parts.push(format!("description={value:?}"));
        }
        if let Some(value) = &self.class_name {
            parts.push(format!("className={value:?}"));
        }
        parts.join(", ")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReportStatus {
    Passed,
    Failed,
    Skipped,
}

impl ReportStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }
}

#[derive(Debug, Clone)]
struct ReportStep {
    name: String,
    status: ReportStatus,
    detail: Option<String>,
}

impl<R: Runtime> EmulatorToolBridge<R> {
    pub(super) fn automation(
        &self,
        caller_session: &str,
        tool: &str,
        arguments: &Value,
    ) -> Result<Reply, String> {
        match tool {
            tools::APPS => self.apps(caller_session, arguments),
            tools::CURRENT_APP => self.current_app(caller_session, arguments),
            tools::RESTART_APP => self.restart_app(caller_session, arguments),
            tools::FIND => self.find(caller_session, arguments),
            tools::CLICK => self.click(caller_session, arguments),
            tools::WAIT_FOR => self.wait_for(caller_session, arguments),
            tools::ASSERT => self.assert_selector(caller_session, arguments),
            tools::REPORT => self.report(caller_session, arguments),
            other => Err(format!("unknown emulator tool {other}")),
        }
    }

    fn session_adb(&self, session_id: &str) -> Result<(PathBuf, String), String> {
        self.service.session_adb(session_id).map_err(emulator_error)
    }

    fn session_screen(&self, session: &EmulatorSession) -> Result<ScreenSize, String> {
        match known_screen(session) {
            Some(screen) => Ok(screen),
            None => {
                let (adb, serial) = self.session_adb(&session.id)?;
                input::read_screen_size(&adb, &serial).map_err(emulator_error)
            }
        }
    }

    fn apps(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let (session, apps) = self.with_action(
            caller_session,
            session_id.as_deref(),
            SessionAction::Use,
            true,
            |_, authorized| {
                let session = authorized.origin.session.clone();
                let (adb, serial) = self.session_adb(&session.id)?;
                let apps = capabilities::list_apps(&adb, &serial).map_err(emulator_error)?;
                Ok((session, apps))
            },
        )?;
        let payload = json!({
            "sessionId": session.id,
            "apps": apps,
        });
        Ok(Reply::Text(payload.to_string()))
    }

    fn current_app(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let (session, app) = self.with_action(
            caller_session,
            session_id.as_deref(),
            SessionAction::Use,
            true,
            |_, authorized| {
                let session = authorized.origin.session.clone();
                let (adb, serial) = self.session_adb(&session.id)?;
                let app = capabilities::current_app(&adb, &serial).map_err(emulator_error)?;
                Ok((session, app))
            },
        )?;
        let component = format!("{}/{}", app.package, app.activity);
        let payload = json!({
            "sessionId": session.id,
            "package": app.package,
            "activity": app.activity,
            "component": component,
        });
        Ok(Reply::Text(payload.to_string()))
    }

    fn restart_app(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let package = required_string(arguments, "package")?;
        let label = package.clone();
        self.with_action(
            caller_session,
            session_id.as_deref(),
            SessionAction::Use,
            true,
            |_, authorized| {
                let session_id = &authorized.origin.session.id;
                let (adb, serial) = self.session_adb(session_id)?;
                capabilities::restart_app(&adb, &serial, &package).map_err(emulator_error)?;
                Ok(Reply::Text(format!("Restarted {label}.")))
            },
        )
    }

    fn find(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let selector = Selector::parse(arguments)?;
        self.with_action(
            caller_session,
            session_id.as_deref(),
            SessionAction::Use,
            true,
            |_, authorized| {
                let session = authorized.origin.session.clone();
                let tree = self
                    .service
                    .accessibility_tree(&session.id)
                    .map_err(emulator_error)?;
                let matches = collect_matches(&tree, &selector);
                let screen = self.session_screen(&session).ok();
                let payload = matches_payload(&session, &selector, &matches, screen);
                Ok(Reply::Text(payload.to_string()))
            },
        )
    }

    fn click(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let selector = Selector::parse(arguments)?;
        self.with_action(
            caller_session,
            session_id.as_deref(),
            SessionAction::Use,
            true,
            |caller, authorized| {
                let session = authorized.origin.session.clone();
                let tree = self
                    .service
                    .accessibility_tree(&session.id)
                    .map_err(emulator_error)?;
                let matches = collect_matches(&tree, &selector);
                if matches.is_empty() {
                    return Err(format!(
                        "no element matches selector {}",
                        selector.describe()
                    ));
                }
                if matches.len() > 1 {
                    return Err(format!(
                        "selector {} matched {} elements; use emulator_find to narrow it",
                        selector.describe(),
                        matches.len()
                    ));
                }
                let node = matches[0];
                let bounds = node.bounds.as_ref().ok_or_else(|| {
                    format!("the element matching {} has no bounds", selector.describe())
                })?;
                let screen = self.session_screen(&session)?;
                let (x, y) = input::normalized_bounds_center(bounds, screen, session.rotation)
                    .map_err(emulator_error)?;
                let fresh = self.caller_context(caller_session)?;
                if fresh.canonical_worktree != caller.canonical_worktree {
                    return Err("this agent's worktree changed during the call".to_owned());
                }
                self.authorize_session(&fresh, &session.id, SessionAction::Use)?;
                self.service
                    .input(&session.id, &EmulatorInput::Tap { x, y })
                    .map_err(emulator_error)?;
                Ok(Reply::Text(format!(
                    "Clicked {} at ({x:.4}, {y:.4}).",
                    selector.describe()
                )))
            },
        )
    }

    fn wait_for(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let selector = Selector::parse(arguments)?;
        let timeout_ms = optional_u32(arguments, "timeoutMs")?.unwrap_or(DEFAULT_WAIT_TIMEOUT_MS);
        if !(1..=MAX_WAIT_TIMEOUT_MS).contains(&timeout_ms) {
            return Err(format!(
                "timeoutMs must be between 1 and {MAX_WAIT_TIMEOUT_MS}"
            ));
        }
        let started = Instant::now();
        let deadline = started + Duration::from_millis(u64::from(timeout_ms));
        let mut resolved_session_id: Option<String> = None;
        loop {
            if Instant::now() >= deadline {
                return Err(wait_timeout_message(timeout_ms, &selector));
            }
            let target = resolved_session_id.as_deref().or(session_id.as_deref());
            let (session, matches) = self.with_action(
                caller_session,
                target,
                SessionAction::Use,
                true,
                |_, authorized| {
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(wait_timeout_message(timeout_ms, &selector));
                    }
                    let remaining = deadline.saturating_duration_since(now);
                    if remaining.is_zero() {
                        return Err(wait_timeout_message(timeout_ms, &selector));
                    }
                    let session = authorized.origin.session.clone();
                    let (adb, serial) = self.session_adb(&session.id)?;
                    let tree = match capabilities::dump_accessibility_tree_within(
                        &adb, &serial, remaining,
                    ) {
                        Ok(tree) => tree,
                        Err(error) => {
                            if Instant::now() >= deadline
                                || matches!(error, EmulatorError::TimedOut(_))
                            {
                                return Err(wait_timeout_message(timeout_ms, &selector));
                            }
                            return Err(emulator_error(error));
                        }
                    };
                    if Instant::now() >= deadline {
                        return Err(wait_timeout_message(timeout_ms, &selector));
                    }
                    let matched = collect_matches(&tree, &selector);
                    let screen = known_screen(&session);
                    let values = matched
                        .iter()
                        .map(|node| node_json(node, &session, screen))
                        .collect::<Vec<_>>();
                    Ok((session, values))
                },
            )?;
            resolved_session_id = Some(session.id.clone());
            if !matches.is_empty() {
                if Instant::now() >= deadline {
                    return Err(wait_timeout_message(timeout_ms, &selector));
                }
                let payload = json!({
                    "sessionId": session.id,
                    "selector": selector.to_json(),
                    "found": true,
                    "elapsedMs": started.elapsed().as_millis(),
                    "matches": matches,
                });
                return Ok(Reply::Text(payload.to_string()));
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(wait_timeout_message(timeout_ms, &selector));
            }
            let remaining = deadline.saturating_duration_since(now);
            std::thread::sleep(WAIT_POLL_INTERVAL.min(remaining));
            if Instant::now() >= deadline {
                return Err(wait_timeout_message(timeout_ms, &selector));
            }
        }
    }

    fn assert_selector(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let selector = Selector::parse(arguments)?;
        let exists = optional_bool(arguments, "exists")?.unwrap_or(true);
        self.with_action(
            caller_session,
            session_id.as_deref(),
            SessionAction::Use,
            true,
            |_, authorized| {
                let session = &authorized.origin.session;
                let tree = self
                    .service
                    .accessibility_tree(&session.id)
                    .map_err(emulator_error)?;
                let matches = collect_matches(&tree, &selector);
                let found = !matches.is_empty();
                if exists && !found {
                    return Err(format!(
                        "assertion failed: no element matches selector {}",
                        selector.describe()
                    ));
                }
                if !exists && found {
                    return Err(format!(
                        "assertion failed: selector {} matched {} element(s), expected none",
                        selector.describe(),
                        matches.len()
                    ));
                }
                let text = if exists {
                    format!(
                        "Assertion passed: selector {} matched {} element(s).",
                        selector.describe(),
                        matches.len()
                    )
                } else {
                    format!(
                        "Assertion passed: no element matches selector {}.",
                        selector.describe()
                    )
                };
                Ok(Reply::Text(text))
            },
        )
    }

    fn report(&self, caller_session: &str, arguments: &Value) -> Result<Reply, String> {
        let session_id = optional_string(arguments, "sessionId")?;
        let title = required_string(arguments, "title")?;
        let steps = parse_report_steps(arguments.get("steps"))?;
        let screenshot = optional_bool(arguments, "screenshot")?.unwrap_or(false);
        let (session, png) = self.with_action(
            caller_session,
            session_id.as_deref(),
            SessionAction::Use,
            true,
            |_, authorized| {
                let session = authorized.origin.session.clone();
                let png = if screenshot {
                    Some(
                        self.service
                            .screenshot_png(&session.id)
                            .map_err(emulator_error)?,
                    )
                } else {
                    None
                };
                Ok((session, png))
            },
        )?;
        let markdown = render_report(&title, &steps, &session);
        match png {
            Some(png) => Ok(Reply::Image {
                text: markdown,
                png,
            }),
            None => Ok(Reply::Text(markdown)),
        }
    }
}

fn known_screen(session: &EmulatorSession) -> Option<ScreenSize> {
    match (session.width, session.height) {
        (Some(width), Some(height)) if width > 0 && height > 0 => {
            Some(ScreenSize { width, height })
        }
        _ => None,
    }
}

fn wait_timeout_message(timeout_ms: u32, selector: &Selector) -> String {
    format!(
        "timed out after {timeout_ms}ms waiting for selector {}",
        selector.describe()
    )
}

fn collect_matches<'a>(
    root: &'a EmulatorAccessibilityNode,
    selector: &Selector,
) -> Vec<&'a EmulatorAccessibilityNode> {
    let mut matches = Vec::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if selector.matches(node) {
            matches.push(node);
        }
        for child in node.children.iter().rev() {
            stack.push(child);
        }
    }
    matches
}

fn bounds_json(bounds: &EmulatorAccessibilityBounds) -> Value {
    json!({
        "left": bounds.left,
        "top": bounds.top,
        "right": bounds.right,
        "bottom": bounds.bottom,
    })
}

fn node_json(
    node: &EmulatorAccessibilityNode,
    session: &EmulatorSession,
    screen: Option<ScreenSize>,
) -> Value {
    let center = match (node.bounds.as_ref(), screen) {
        (Some(bounds), Some(screen)) => {
            input::normalized_bounds_center(bounds, screen, session.rotation)
                .ok()
                .map(|(x, y)| json!({ "x": x, "y": y }))
        }
        _ => None,
    };
    json!({
        "className": node.class_name,
        "text": node.text,
        "resourceId": node.resource_id,
        "description": node.content_desc,
        "contentDesc": node.content_desc,
        "packageName": node.package_name,
        "clickable": node.clickable,
        "enabled": node.enabled,
        "focused": node.focused,
        "scrollable": node.scrollable,
        "bounds": node.bounds.as_ref().map(bounds_json),
        "center": center,
    })
}

fn matches_payload(
    session: &EmulatorSession,
    selector: &Selector,
    matches: &[&EmulatorAccessibilityNode],
    screen: Option<ScreenSize>,
) -> Value {
    let matches = matches
        .iter()
        .map(|node| node_json(node, session, screen))
        .collect::<Vec<_>>();
    json!({
        "sessionId": session.id,
        "selector": selector.to_json(),
        "count": matches.len(),
        "matches": matches,
    })
}

fn parse_report_steps(value: Option<&Value>) -> Result<Vec<ReportStep>, String> {
    let steps = value
        .and_then(Value::as_array)
        .ok_or_else(|| "steps is required and must be an array".to_owned())?;
    let mut parsed = Vec::with_capacity(steps.len());
    for (index, step) in steps.iter().enumerate() {
        let object = step
            .as_object()
            .ok_or_else(|| format!("steps[{index}] must be an object"))?;
        for key in object.keys() {
            if !matches!(key.as_str(), "name" | "status" | "detail") {
                return Err(format!("steps[{index}] has unknown field {key}"));
            }
        }
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("steps[{index}].name is required"))?
            .to_owned();
        let status = match object.get("status").and_then(Value::as_str) {
            Some("passed") => ReportStatus::Passed,
            Some("failed") => ReportStatus::Failed,
            Some("skipped") => ReportStatus::Skipped,
            Some(other) => {
                return Err(format!(
                    "steps[{index}].status must be passed, failed or skipped, not {other}"
                ));
            }
            None => return Err(format!("steps[{index}].status is required")),
        };
        let detail = match object.get("detail") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => Some(text.clone()),
            Some(_) => return Err(format!("steps[{index}].detail must be a string")),
        };
        parsed.push(ReportStep {
            name,
            status,
            detail,
        });
    }
    Ok(parsed)
}

fn render_report(title: &str, steps: &[ReportStep], session: &EmulatorSession) -> String {
    let passed = steps
        .iter()
        .filter(|step| step.status == ReportStatus::Passed)
        .count();
    let failed = steps
        .iter()
        .filter(|step| step.status == ReportStatus::Failed)
        .count();
    let skipped = steps
        .iter()
        .filter(|step| step.status == ReportStatus::Skipped)
        .count();
    let mut lines = Vec::new();
    lines.push(format!("# {}", single_line(title)));
    lines.push(String::new());
    lines.push(format!(
        "- **Emulator session:** `{}` ({}, {})",
        session.id,
        single_line(&session.device_name),
        single_line(&session.device_id)
    ));
    lines.push(format!(
        "- **Result:** {passed} passed, {failed} failed, {skipped} skipped"
    ));
    lines.push(String::new());
    lines.push("## Steps".to_owned());
    lines.push(String::new());
    if steps.is_empty() {
        lines.push("_No steps reported._".to_owned());
    } else {
        for (index, step) in steps.iter().enumerate() {
            lines.push(format!(
                "{}. **{}** — {}",
                index + 1,
                single_line(&step.name),
                step.status.as_str()
            ));
            if let Some(detail) = &step.detail {
                let detail = detail.trim_end_matches(['\r', '\n']);
                if !detail.is_empty() {
                    for line in detail.lines() {
                        lines.push(format!("   {line}"));
                    }
                }
            }
        }
    }
    let mut markdown = lines.join("\n");
    markdown.push('\n');
    markdown
}

fn single_line(value: &str) -> String {
    value
        .split(['\r', '\n'])
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
