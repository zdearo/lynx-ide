//! The pointer and form interactions an agent can ask for beyond a plain click: hovering,
//! dragging, double-clicking, right-clicking, filling a form and finding text on the page.
//!
//! Everything here acts through the same real input path as a person at the keyboard and mouse:
//! the pointer moves first, the engine gets real mouse or key events, and the element refs come
//! from the page's own snapshot. Nothing reaches for DevTools to change a page behind its back.

use std::collections::HashSet;

use super::*;

/// One `fill_form` call fills at most this many fields, so a single call cannot pin the page.
const MAX_FIELDS: usize = 100;
/// The longest text a single field may be given.
const MAX_FIELD_TEXT: usize = 10_000;
/// The longest text `find` searches for.
const MAX_FIND_TEXT: usize = 500;
/// How many moves a drag makes between its two ends.
const DRAG_STEPS: i32 = 12;

type DragEnds = ((i32, i32), (i32, i32));

impl PageCall {
    /// Runs one of the interaction tools. The router only sends it the six it owns.
    pub(super) fn run_interaction(
        &self,
        tool: Tool,
        arguments: &Value,
    ) -> Result<ToolOutput, ToolFailure> {
        match tool {
            Tool::Hover => self.hover(arguments),
            Tool::Drag => self.drag(arguments),
            Tool::DoubleClick => self.double_click(arguments),
            Tool::RightClick => self.right_click(arguments),
            Tool::FillForm => self.fill_form(arguments),
            Tool::Find => self.find(arguments),
            other => Err(ToolFailure::UnknownTool(other.name().to_owned())),
        }
    }

    /// The person may have taken the tab or typed in it since the call began: composite actions
    /// check again before every step that touches the page.
    fn ensure_agent_can_act(&self) -> Result<(), ToolFailure> {
        if self.service.holder_of(self.page) == Holder::Person {
            return Err(Refusal::PersonInControl.into());
        }
        if self.service.hides_values(self.page) {
            return Err(Refusal::TypedByPerson.into());
        }
        Ok(())
    }

    /// Moves the pointer over an element without pressing anything. The page sees a real mouse
    /// move at the element's centre, so hover-only menus and tooltips behave as they do for a
    /// person.
    fn hover(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.require_allowed_page()?;
        self.ensure_agent_can_act()?;
        let reference = text_argument(arguments, "ref")?;
        let node = self.node_of(&reference)?;
        let (x, y) = self.centre_of(node)?;

        self.service
            .send(self.page, PageCommand::Focus { focused: true })?;
        self.glide_to(x, y);
        self.service.agent_cursor(self.page, CursorShape::Arrow);
        self.ensure_agent_can_act()?;
        self.send_mouse_move(x, y, 0)?;
        std::thread::sleep(Duration::from_millis(120));
        self.leave_forbidden_site()?;
        let label = self.element_label(&reference);
        Ok(ToolOutput::text(format!(
            "Hovering over {label} at ({x}, {y})."
        )))
    }

    /// Drags from one element to another with real mouse events: the button is pressed at the
    /// start, the pointer moves with the button held, and it is released at the end. If anything
    /// fails in between, the button is still released.
    fn drag(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.require_allowed_page()?;
        self.ensure_agent_can_act()?;
        let from_reference = text_argument(arguments, "fromRef")?;
        let to_reference = text_argument(arguments, "toRef")?;
        let from_node = self.node_of(&from_reference)?;
        let to_node = self.node_of(&to_reference)?;
        let (from, to) = self.drag_ends(from_node, to_node, &from_reference, &to_reference)?;

        let before = self.service.state_of(self.page);
        let loads = self.service.loads_started(self.page);
        self.service
            .send(self.page, PageCommand::Focus { focused: true })?;
        self.glide_to(from.0, from.1);
        self.service.agent_cursor(self.page, CursorShape::Arrow);
        self.service.agent_clicks(self.page);

        self.send_mouse_move(from.0, from.1, 0)?;
        std::thread::sleep(Duration::from_millis(40));
        self.ensure_agent_can_act()?;
        if let Err(error) = self.service.send(
            self.page,
            PageCommand::MouseClick {
                x: from.0,
                y: from.1,
                button: MouseButton::Left,
                pressed: true,
                clicks: 1,
                modifiers: modifiers::LEFT_BUTTON,
            },
        ) {
            // A press that failed may still have reached the engine: lift the button anyway.
            let _ = self.release_at(from.0, from.1, MouseButton::Left, 1);
            return Err(error.into());
        }

        // A button that is down must go back up, whatever happens while the pointer travels.
        let (at, mut failure) = self.drag_moves(from, to);
        if let Err(error) = self.release_at(at.0, at.1, MouseButton::Left, 1) {
            failure.get_or_insert(error);
        }
        if let Some(failure) = failure {
            return Err(failure);
        }

        std::thread::sleep(Duration::from_millis(80));
        self.service
            .wait_until_loaded(self.page, loads, LOAD_TIMEOUT);
        self.leave_forbidden_site()?;

        let after = self.service.state_of(self.page);
        let from_label = self.element_label(&from_reference);
        let to_label = self.element_label(&to_reference);
        let mut text = format!("Dragged from {from_label} to {to_label}.");
        if after.url != before.url || after.title != before.title {
            text.push_str(" The page changed:\n\n");
            text.push_str(&self.snapshot()?);
        }
        Ok(ToolOutput::text(text))
    }

    /// Double-clicks an element with real input: the engine sees a first click and then a second
    /// click counted as a double, which is what makes a `dblclick` fire.
    fn double_click(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.require_allowed_page()?;
        self.ensure_agent_can_act()?;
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
        self.send_mouse_move(x, y, 0)?;
        std::thread::sleep(Duration::from_millis(40));
        self.ensure_agent_can_act()?;
        self.press_at(x, y, MouseButton::Left, 1, modifiers::LEFT_BUTTON)?;
        std::thread::sleep(Duration::from_millis(60));
        self.ensure_agent_can_act()?;
        self.press_at(x, y, MouseButton::Left, 2, modifiers::LEFT_BUTTON)?;
        std::thread::sleep(Duration::from_millis(80));
        self.service
            .wait_until_loaded(self.page, loads, LOAD_TIMEOUT);
        self.leave_forbidden_site()?;

        let after = self.service.state_of(self.page);
        let label = self.element_label(&reference);
        let mut text = format!("Double-clicked {label}.");
        if after.url != before.url || after.title != before.title {
            text.push_str(" The page changed:\n\n");
            text.push_str(&self.snapshot()?);
        }
        Ok(ToolOutput::text(text))
    }

    /// Right-clicks an element with real input, so the page's own context menu handler runs.
    fn right_click(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.require_allowed_page()?;
        self.ensure_agent_can_act()?;
        let reference = text_argument(arguments, "ref")?;
        let node = self.node_of(&reference)?;
        let (x, y) = self.centre_of(node)?;

        let loads = self.service.loads_started(self.page);
        self.service
            .send(self.page, PageCommand::Focus { focused: true })?;
        self.glide_to(x, y);
        self.service.agent_cursor(self.page, CursorShape::Arrow);
        self.service.agent_clicks(self.page);
        self.send_mouse_move(x, y, 0)?;
        std::thread::sleep(Duration::from_millis(40));
        self.ensure_agent_can_act()?;
        self.press_at(x, y, MouseButton::Right, 1, modifiers::RIGHT_BUTTON)?;
        std::thread::sleep(Duration::from_millis(80));
        self.service
            .wait_until_loaded(self.page, loads, LOAD_TIMEOUT);
        self.leave_forbidden_site()?;
        let label = self.element_label(&reference);
        Ok(ToolOutput::text(format!("Right-clicked {label}.")))
    }

    /// Fills several form fields in one call. Every field is checked before any of them is
    /// touched, so a bad ref or an impossible value writes nothing at all.
    fn fill_form(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.require_allowed_page()?;
        self.ensure_agent_can_act()?;
        let fields = arguments
            .get("fields")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                ToolFailure::BadArguments("fields is required and must be a list".to_owned())
            })?;
        if fields.is_empty() {
            return Err(ToolFailure::BadArguments(
                "fields is empty: give at least one field to fill".to_owned(),
            ));
        }
        if fields.len() > MAX_FIELDS {
            let count = fields.len();
            return Err(ToolFailure::BadArguments(format!(
                "fields has {count} entries; at most {MAX_FIELDS} are allowed"
            )));
        }

        // Validate everything first: no field is written until the whole plan is sound.
        let mut plans = Vec::with_capacity(fields.len());
        let mut seen = HashSet::new();
        for field in fields {
            let reference = field.get("ref").and_then(Value::as_str).ok_or_else(|| {
                ToolFailure::BadArguments(
                    "every field needs a ref from the latest snapshot".to_owned(),
                )
            })?;
            let value = field.get("value").ok_or_else(|| {
                ToolFailure::BadArguments(format!("the field {reference} has no value"))
            })?;
            let node = self.node_of(reference)?;
            if !seen.insert(node) {
                return Err(ToolFailure::BadArguments(format!(
                    "field {reference} repeats an element already listed"
                )));
            }
            plans.push(self.plan_field(node, reference, value)?);
        }

        let mut done = 0usize;
        for plan in &plans {
            let outcome = self
                .ensure_agent_can_act()
                .and_then(|()| self.apply_field(plan));
            if let Err(error) = outcome {
                let note = if done == 0 {
                    "No field was changed.".to_owned()
                } else {
                    format!("{done} field(s) were changed before it.")
                };
                return Err(match error {
                    ToolFailure::Refused(refusal) => ToolFailure::Refused(refusal),
                    other => ToolFailure::Failed(format!("{other}; {note}")),
                });
            }
            done += 1;
        }

        let summary = plans
            .iter()
            .map(|plan| {
                let reference = &plan.reference;
                let kind = match &plan.action {
                    FieldAction::Checkbox { checked, current } if *checked == *current => {
                        "checkbox, already set"
                    }
                    other => other.name(),
                };
                format!("{reference} ({kind})")
            })
            .collect::<Vec<_>>()
            .join(", ");
        Ok(ToolOutput::text(format!(
            "Filled {done} field(s): {summary}."
        )))
    }

    /// Finds the first (or last) piece of text on the page, brings it into view and selects it,
    /// and reports where it is and what surrounds it.
    fn find(&self, arguments: &Value) -> Result<ToolOutput, ToolFailure> {
        self.require_allowed_page()?;
        self.ensure_agent_can_act()?;
        let text = text_argument(arguments, "text")?;
        if text.trim().is_empty() {
            return Err(ToolFailure::BadArguments(
                "text is required and must not be empty".to_owned(),
            ));
        }
        if text.chars().count() > MAX_FIND_TEXT {
            return Err(ToolFailure::BadArguments(format!(
                "text may be at most {MAX_FIND_TEXT} characters"
            )));
        }
        let match_case = arguments
            .get("matchCase")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let backwards = arguments
            .get("backwards")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let needle = serde_json::to_string(&text).unwrap_or_else(|_| "\"\"".to_owned());
        // The needle goes in last so placeholder-like text inside it is never rewritten.
        let expression = FIND_SCRIPT
            .replace("__MATCH_CASE__", if match_case { "true" } else { "false" })
            .replace("__BACKWARDS__", if backwards { "true" } else { "false" })
            .replace("__NEEDLE__", &needle);
        let answer = self.cdp(
            "Runtime.evaluate",
            json!({ "expression": expression, "returnByValue": true }),
        )?;
        if let Some(details) = answer.get("exceptionDetails") {
            let message = details
                .get("exception")
                .and_then(|exception| exception.get("description"))
                .and_then(Value::as_str)
                .or_else(|| details.get("text").and_then(Value::as_str))
                .unwrap_or("the page raised an error");
            let message = clip_text(message, 300);
            return Err(ToolFailure::Failed(format!(
                "could not search the page: {message}"
            )));
        }
        let reading: Value = answer["result"]["value"]
            .as_str()
            .and_then(|value| serde_json::from_str(value).ok())
            .unwrap_or(Value::Null);
        if let Some(error) = reading["error"].as_str() {
            let error = clip_text(error, 300);
            return Err(ToolFailure::Failed(format!(
                "could not search the page: {error}"
            )));
        }
        if reading["found"] != json!(true) {
            return Err(ToolFailure::Failed(format!(
                "the text {text:?} is not on the page"
            )));
        }

        let container = describe_container(&reading);
        let x = reading["x"].as_i64().unwrap_or_default();
        let y = reading["y"].as_i64().unwrap_or_default();
        let shown = reading["width"].as_i64().unwrap_or_default() > 0
            || reading["height"].as_i64().unwrap_or_default() > 0;
        let place = if shown {
            format!("at ({x}, {y})")
        } else {
            "on the page".to_owned()
        };
        let order = if backwards {
            let count = reading["count"].as_u64().unwrap_or(1);
            format!(" (the last of {count} match(es))")
        } else {
            " (the first match)".to_owned()
        };
        Ok(ToolOutput::text(format!(
            "Found {text:?} {place} inside {container}{order}."
        )))
    }

    /// The two ends of a drag, both on screen at once when the page allows it. The start is
    /// scrolled into view first, then the end, and both positions are read again afterwards so
    /// neither is stale from a scroll.
    fn drag_ends(
        &self,
        from_node: i64,
        to_node: i64,
        from_reference: &str,
        to_reference: &str,
    ) -> Result<DragEnds, ToolFailure> {
        self.scroll_into_view(from_node)?;
        let first_from = self.box_centre(from_node)?;
        let first_to = self.box_centre(to_node)?;
        if self.on_screen(first_from) && self.on_screen(first_to) {
            return Ok((first_from, first_to));
        }

        self.scroll_into_view(to_node)?;
        let to = self.box_centre(to_node)?;
        let from = self.box_centre(from_node)?;
        if self.on_screen(from) && self.on_screen(to) {
            return Ok((from, to));
        }
        Err(ToolFailure::Failed(format!(
            "a drag needs {from_reference} and {to_reference} on the page at the same time; scroll so both are visible, then take a new snapshot"
        )))
    }

    /// Moves the pointer between the two ends of a drag with the left button held. Returns where
    /// it stopped and why it stopped early, so the caller still lifts the button there.
    fn drag_moves(&self, from: (i32, i32), to: (i32, i32)) -> ((i32, i32), Option<ToolFailure>) {
        let mut at = from;
        for step in 1..=DRAG_STEPS {
            if let Err(error) = self.ensure_agent_can_act() {
                return (at, Some(error));
            }
            let progress = f64::from(step) / f64::from(DRAG_STEPS);
            let x = (f64::from(from.0) + f64::from(to.0 - from.0) * progress).round() as i32;
            let y = (f64::from(from.1) + f64::from(to.1 - from.1) * progress).round() as i32;
            if let Err(error) = self.send_mouse_move(x, y, modifiers::LEFT_BUTTON) {
                return (at, Some(error));
            }
            at = (x, y);
            std::thread::sleep(Duration::from_millis(16));
        }
        (at, None)
    }

    fn send_mouse_move(&self, x: i32, y: i32, modifiers: u32) -> Result<(), ToolFailure> {
        self.service.send(
            self.page,
            PageCommand::MouseMove {
                x,
                y,
                modifiers,
                leave: false,
            },
        )?;
        Ok(())
    }

    /// One press and release of a mouse button at a point, with the button flag set.
    fn press_at(
        &self,
        x: i32,
        y: i32,
        button: MouseButton,
        clicks: u8,
        modifiers: u32,
    ) -> Result<(), ToolFailure> {
        if let Err(error) = self.service.send(
            self.page,
            PageCommand::MouseClick {
                x,
                y,
                button,
                pressed: true,
                clicks,
                modifiers,
            },
        ) {
            // A press that failed may still have reached the engine: try to lift the button.
            let _ = self.release_at(x, y, button, clicks);
            return Err(error.into());
        }
        self.release_at(x, y, button, clicks)
    }

    /// Lifts a button at a point, with no button modifier since the button is no longer down.
    /// A drag calls it after its travels, so a failure there still leaves nothing pressed when
    /// it can be helped; a failed send is tried once more.
    fn release_at(
        &self,
        x: i32,
        y: i32,
        button: MouseButton,
        clicks: u8,
    ) -> Result<(), ToolFailure> {
        let release = || {
            self.service.send(
                self.page,
                PageCommand::MouseClick {
                    x,
                    y,
                    button,
                    pressed: false,
                    clicks,
                    modifiers: 0,
                },
            )
        };
        match release() {
            Ok(()) => Ok(()),
            Err(_) => {
                release()?;
                Ok(())
            }
        }
    }

    /// The middle of an element, without scrolling the page first.
    fn box_centre(&self, node: i64) -> Result<(i32, i32), ToolFailure> {
        let model = self
            .cdp("DOM.getBoxModel", json!({ "backendNodeId": node }))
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
        Ok((x.round() as i32, y.round() as i32))
    }

    fn scroll_into_view(&self, node: i64) -> Result<(), ToolFailure> {
        self.cdp(
            "DOM.scrollIntoViewIfNeeded",
            json!({ "backendNodeId": node }),
        )
        .map_err(|_| ToolFailure::ElementGone)?;
        Ok(())
    }

    /// Whether a point is inside the visible part of the page. An unknown viewport does not
    /// block the drag: the engine still receives the real events.
    fn on_screen(&self, (x, y): (i32, i32)) -> bool {
        let Some((width, height)) = self.viewport_size() else {
            return true;
        };
        (0..width).contains(&x) && (0..height).contains(&y)
    }

    fn viewport_size(&self) -> Option<(i32, i32)> {
        let answer = self
            .cdp(
                "Runtime.evaluate",
                json!({
                    "expression": "JSON.stringify({ w: innerWidth, h: innerHeight })",
                    "returnByValue": true,
                }),
            )
            .ok()?;
        let reading: Value = answer["result"]["value"]
            .as_str()
            .and_then(|value| serde_json::from_str(value).ok())?;
        let width = i32::try_from(reading["w"].as_i64()?).ok()?;
        let height = i32::try_from(reading["h"].as_i64()?).ok()?;
        (width > 0 && height > 0).then_some((width, height))
    }

    /// The page's own name for an element, for telling the person what was touched.
    fn element_label(&self, reference: &str) -> String {
        match self.refs().name_of(reference) {
            Some(name) => format!("\"{name}\""),
            None => reference.to_owned(),
        }
    }

    /// Checks one field against the value it is given and turns it into a plan. Nothing is
    /// written here, and no argument value is echoed back in an error.
    fn plan_field(
        &self,
        node: i64,
        reference: &str,
        value: &Value,
    ) -> Result<FieldPlan, ToolFailure> {
        let info = self.call_on_node(node, FIELD_INFO, &[])?;
        let kind = info["kind"].as_str().unwrap_or_default();
        match kind {
            "text" => {
                let text = text_value(value)
                    .ok_or_else(|| field_error(reference, "expects text, not the value given"))?;
                if info["disabled"] == json!(true) {
                    return Err(field_error(reference, "is disabled"));
                }
                if info["readOnly"] == json!(true) {
                    return Err(field_error(reference, "is read-only"));
                }
                let units = utf16_len(&text);
                if units > MAX_FIELD_TEXT {
                    return Err(field_error(
                        reference,
                        &format!("allows at most {MAX_FIELD_TEXT} characters"),
                    ));
                }
                let trimmed = text.trim();
                if info["type"].as_str() == Some("number")
                    && !trimmed.is_empty()
                    && !trimmed.parse::<f64>().is_ok_and(f64::is_finite)
                {
                    return Err(field_error(
                        reference,
                        "is a number field that needs a finite number",
                    ));
                }
                let max = info["maxLength"].as_i64().unwrap_or(-1);
                if max >= 0 && i64::try_from(units).unwrap_or(i64::MAX) > max {
                    return Err(field_error(
                        reference,
                        &format!("allows at most {max} characters"),
                    ));
                }
                Ok(FieldPlan {
                    node,
                    reference: reference.to_owned(),
                    action: FieldAction::Text(text),
                })
            }
            "select" => {
                let wanted = text_value(value).ok_or_else(|| {
                    field_error(reference, "expects the option's value or label as text")
                })?;
                if info["disabled"] == json!(true) {
                    return Err(field_error(reference, "is disabled"));
                }
                if utf16_len(&wanted) > MAX_FIELD_TEXT {
                    return Err(field_error(
                        reference,
                        &format!("allows at most {MAX_FIELD_TEXT} characters"),
                    ));
                }
                let offered = info["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|option| {
                        option["disabled"] != json!(true)
                            && (option["value"].as_str() == Some(wanted.as_str())
                                || option["text"].as_str() == Some(wanted.as_str()))
                    });
                if !offered {
                    return Err(field_error(
                        reference,
                        "has no enabled option matching the given value",
                    ));
                }
                Ok(FieldPlan {
                    node,
                    reference: reference.to_owned(),
                    action: FieldAction::Select(wanted),
                })
            }
            "checkbox" => {
                let wanted = checkbox_value(value).ok_or_else(|| {
                    field_error(
                        reference,
                        "expects true or false for a checkbox, not the value given",
                    )
                })?;
                if info["disabled"] == json!(true) {
                    return Err(field_error(reference, "is disabled"));
                }
                let current = info["checked"] == json!(true);
                if !wanted && current && info["type"].as_str() == Some("radio") {
                    return Err(field_error(
                        reference,
                        "is a radio button, which cannot be unchecked",
                    ));
                }
                Ok(FieldPlan {
                    node,
                    reference: reference.to_owned(),
                    action: FieldAction::Checkbox {
                        checked: wanted,
                        current,
                    },
                })
            }
            _ => Err(field_error(
                reference,
                info["reason"]
                    .as_str()
                    .unwrap_or("is not a field that can be filled"),
            )),
        }
    }

    /// Writes one validated field with the same real input a person would use.
    fn apply_field(&self, plan: &FieldPlan) -> Result<(), ToolFailure> {
        match &plan.action {
            FieldAction::Text(text) => self.fill_text_field(plan, text)?,
            FieldAction::Select(value) => self.choose_field(plan, value)?,
            FieldAction::Checkbox { checked, current } => {
                if *checked != *current {
                    self.click_field(plan.node)?;
                }
            }
        }
        // Typing into a field can run a handler that navigates; a page the agent may not use is
        // blanked before the next field.
        self.leave_forbidden_site()
    }

    /// Focuses a text field, replaces its contents with real key input, and clears it when the
    /// value is empty (selecting alone leaves the old text in place without a deletion).
    fn fill_text_field(&self, plan: &FieldPlan, text: &str) -> Result<(), ToolFailure> {
        self.ensure_agent_can_act()?;
        let loads = self.service.loads_started(self.page);
        self.service
            .send(self.page, PageCommand::Focus { focused: true })?;
        if let Ok((x, y)) = self.centre_of(plan.node) {
            self.glide_to(x, y);
            self.service.agent_cursor(self.page, CursorShape::IBeam);
        }
        self.ensure_agent_can_act()?;
        self.cdp("DOM.focus", json!({ "backendNodeId": plan.node }))
            .map_err(|_| ToolFailure::ElementGone)?;
        self.call_on_node(plan.node, super::SELECT_CONTENTS, &[])?;
        self.ensure_agent_can_act()?;
        if text.is_empty() {
            let key = super::key_names::parse("Delete")
                .ok_or_else(|| ToolFailure::Failed("the Delete key is not known".to_owned()))?;
            self.press(key)?;
        } else {
            self.service.send(
                self.page,
                PageCommand::Text {
                    text: text.to_owned(),
                },
            )?;
        }
        std::thread::sleep(Duration::from_millis(80));
        self.wait_for_load_if_started(loads);
        Ok(())
    }

    /// Chooses a validated option of a select with a real click and the page's change event.
    fn choose_field(&self, plan: &FieldPlan, value: &str) -> Result<(), ToolFailure> {
        self.ensure_agent_can_act()?;
        let loads = self.service.loads_started(self.page);
        if let Ok((x, y)) = self.centre_of(plan.node) {
            self.glide_to(x, y);
            self.service.agent_cursor(self.page, CursorShape::Arrow);
            self.service.agent_clicks(self.page);
        }
        self.ensure_agent_can_act()?;
        let chosen = self.call_on_node(
            plan.node,
            super::CHOOSE_OPTION,
            &[json!({ "value": value })],
        )?;
        if chosen.as_str().is_none() {
            let reference = &plan.reference;
            return Err(ToolFailure::Failed(format!(
                "could not choose an option for field {reference}"
            )));
        }
        std::thread::sleep(Duration::from_millis(80));
        self.wait_for_load_if_started(loads);
        Ok(())
    }

    /// Clicks a field with real left-button input, with the button flag set, and lets any load
    /// it starts finish.
    fn click_field(&self, node: i64) -> Result<(), ToolFailure> {
        self.ensure_agent_can_act()?;
        let (x, y) = self.centre_of(node)?;
        let loads = self.service.loads_started(self.page);
        self.service
            .send(self.page, PageCommand::Focus { focused: true })?;
        self.glide_to(x, y);
        self.service.agent_cursor(self.page, CursorShape::Arrow);
        self.service.agent_clicks(self.page);
        self.send_mouse_move(x, y, 0)?;
        std::thread::sleep(Duration::from_millis(40));
        self.ensure_agent_can_act()?;
        self.press_at(x, y, MouseButton::Left, 1, modifiers::LEFT_BUTTON)?;
        std::thread::sleep(Duration::from_millis(60));
        self.service
            .wait_until_loaded(self.page, loads, LOAD_TIMEOUT);
        self.leave_forbidden_site()
    }

    /// Waits out a load that a field action began, without adding the grace wait when none did.
    fn wait_for_load_if_started(&self, loads_before: u32) {
        if self.service.loads_started(self.page) != loads_before {
            self.service
                .wait_until_loaded(self.page, loads_before, LOAD_TIMEOUT);
        }
    }
}

/// What filling one field will do.
struct FieldPlan {
    node: i64,
    reference: String,
    action: FieldAction,
}

enum FieldAction {
    Text(String),
    Select(String),
    Checkbox { checked: bool, current: bool },
}

impl FieldAction {
    fn name(&self) -> &'static str {
        match self {
            Self::Text(_) => "text",
            Self::Select(_) => "select",
            Self::Checkbox { .. } => "checkbox",
        }
    }
}

/// Describes the element a form field turned out to be, and refuses the ones that cannot be
/// filled. It runs with `this` set to the field.
const FIELD_INFO: &str = "function() {
  const el = this;
  if (!el || el.nodeType !== 1) {
    return { kind: 'unsupported', reason: 'is not an element' };
  }
  const tag = el.tagName.toLowerCase();
  const type = (el.getAttribute('type') || '').toLowerCase();
  const disabled = el.matches(':disabled') || el.disabled === true || el.getAttribute('aria-disabled') === 'true' || Boolean(el.closest('[aria-disabled=\"true\"]'));
  const readOnly = el.readOnly === true || el.getAttribute('aria-readonly') === 'true' || Boolean(el.closest('[aria-readonly=\"true\"]'));
  if (tag === 'select') {
    const options = [...el.options].map((option) => ({
      value: option.value,
      text: (option.text || '').trim(),
      disabled: option.matches(':disabled') || option.disabled === true || option.getAttribute('aria-disabled') === 'true',
    }));
    return { kind: 'select', disabled: disabled, options: options };
  }
  if (tag === 'input' || tag === 'textarea') {
    if (tag === 'input' && (type === 'checkbox' || type === 'radio')) {
      return {
        kind: 'checkbox',
        disabled: disabled,
        checked: el.checked === true,
        type: type
      };
    }
    if (tag === 'input' && ['file', 'button', 'submit', 'reset', 'image', 'hidden', 'color', 'range', 'date', 'datetime-local', 'time', 'month', 'week'].includes(type)) {
      return { kind: 'unsupported', reason: 'is a ' + (type || 'control') + ' input' };
    }
    const maxLength = typeof el.maxLength === 'number' && el.maxLength >= 0 ? el.maxLength : -1;
    return { kind: 'text', disabled: disabled, readOnly: readOnly, maxLength: maxLength, type: type };
  }
  if (el.isContentEditable) {
    return { kind: 'text', disabled: disabled, readOnly: readOnly, maxLength: -1, type: 'contenteditable' };
  }
  const role = (el.getAttribute('role') || '').toLowerCase();
  if (role === 'checkbox' || role === 'switch' || role === 'radio') {
    return {
      kind: 'checkbox',
      disabled: disabled,
      checked: el.getAttribute('aria-checked') === 'true',
      type: role === 'radio' ? 'radio' : 'checkbox'
    };
  }
  return { kind: 'unsupported', reason: 'is a ' + tag + ' element, not a form field' };
}";

/// Finds the asked-for text in the page's visible text nodes, selects it, scrolls it into view
/// and reports the match along with the element around it. Matching uses a regular expression on
/// the original text, so case folding never shifts the offsets of a selection.
const FIND_SCRIPT: &str = r#"(() => {
  try {
    const needle = __NEEDLE__;
    const matchCase = __MATCH_CASE__;
    const backwards = __BACKWARDS__;
    const root = document.body || document.documentElement;
    if (!root) return JSON.stringify({ found: false });
    const escapeRegExp = (value) => value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const pattern = escapeRegExp(needle);
    const flags = matchCase ? 'g' : 'gi';
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
      acceptNode(node) {
        const parent = node.parentElement;
        if (!parent) return NodeFilter.FILTER_REJECT;
        if (parent.closest('script, style, noscript, template, [aria-hidden="true"]')) {
          return NodeFilter.FILTER_REJECT;
        }
        if (getComputedStyle(parent).visibility === 'hidden') {
          return NodeFilter.FILTER_REJECT;
        }
        for (let el = parent; el; el = el.parentElement) {
          if (getComputedStyle(el).display === 'none') {
            return NodeFilter.FILTER_REJECT;
          }
        }
        return node.nodeValue && node.nodeValue.trim()
          ? NodeFilter.FILTER_ACCEPT
          : NodeFilter.FILTER_REJECT;
      }
    });
    let found = null;
    let foundOffset = 0;
    let foundLength = 0;
    let count = 0;
    let node;
    while ((node = walker.nextNode())) {
      const source = node.nodeValue;
      const matcher = new RegExp(pattern, flags);
      let match;
      while ((match = matcher.exec(source)) !== null) {
        if (match[0].length === 0) {
          matcher.lastIndex += 1;
          continue;
        }
        if (!backwards) {
          found = node;
          foundOffset = match.index;
          foundLength = match[0].length;
          count = 1;
          break;
        }
        count += 1;
        found = node;
        foundOffset = match.index;
        foundLength = match[0].length;
      }
      if (found && !backwards) break;
    }
    if (!found) return JSON.stringify({ found: false });
    const range = document.createRange();
    range.setStart(found, foundOffset);
    range.setEnd(found, foundOffset + foundLength);
    const selection = window.getSelection();
    if (selection) {
      selection.removeAllRanges();
      selection.addRange(range);
    }
    const around = found.parentElement;
    let target = around;
    while (target && !target.matches('a, button, input, textarea, select, label, [role], [contenteditable="true"]')) {
      target = target.parentElement;
    }
    const scrollTo = around || root;
    try {
      scrollTo.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    } catch (error) {
      scrollTo.scrollIntoView();
    }
    const rect = range.getBoundingClientRect();
    const chosen = target || around;
    const tag = chosen ? chosen.tagName.toLowerCase() : '';
    const role = chosen ? (chosen.getAttribute('role') || '').slice(0, 60) : '';
    const label = chosen ? ((chosen.getAttribute('aria-label') || '').trim().slice(0, 120)) : '';
    const rawHref = chosen ? (chosen.getAttribute('href') || '') : '';
    let href = '';
    if (rawHref) {
      try {
        const url = new URL(rawHref, location.href);
        if (url.protocol === 'http:' || url.protocol === 'https:') {
          url.username = '';
          url.password = '';
          url.search = '';
          url.hash = '';
          href = url.href.slice(0, 200);
        }
      } catch (error) {
        href = '';
      }
    }
    const text = around ? ((around.innerText || '').trim().replace(/\s+/g, ' ').slice(0, 120)) : '';
    return JSON.stringify({
      found: true,
      count: count,
      tag: tag,
      role: role,
      label: label,
      href: href,
      text: text,
      x: Math.round(rect.left + rect.width / 2),
      y: Math.round(rect.top + rect.height / 2),
      width: Math.round(rect.width),
      height: Math.round(rect.height)
    });
  } catch (error) {
    const message = error && error.message ? String(error.message) : String(error);
    return JSON.stringify({ found: false, error: message.slice(0, 200) });
  }
})()"#;

fn describe_container(reading: &Value) -> String {
    let tag = reading["tag"].as_str().unwrap_or_default();
    let role = reading["role"].as_str().unwrap_or_default();
    let label = reading["label"].as_str().unwrap_or_default();
    let href = reading["href"].as_str().unwrap_or_default();
    let text = reading["text"].as_str().unwrap_or_default();
    let mut parts = Vec::new();
    if !tag.is_empty() {
        parts.push(tag.to_owned());
    }
    if !role.is_empty() {
        parts.push(format!("role {role}"));
    }
    let name = if !label.is_empty() { label } else { text };
    if !name.is_empty() {
        parts.push(format!("{name:?}"));
    }
    if !href.is_empty() {
        parts.push(format!("link {href}"));
    }
    if parts.is_empty() {
        "the page".to_owned()
    } else {
        parts.join(" ")
    }
}

fn text_value(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn checkbox_value(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(checked) => Some(*checked),
        Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" | "checked" => Some(true),
            "false" | "0" | "no" | "off" | "unchecked" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn field_error(reference: &str, reason: &str) -> ToolFailure {
    ToolFailure::BadArguments(format!("field {reference} {reason}"))
}

/// Length in UTF-16 code units, which is what an HTML field's maxLength counts.
fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn clip_text(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut clipped: String = text.chars().take(limit).collect();
    clipped.push_str("...");
    clipped
}
