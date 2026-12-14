//! What the person does on a tab they hold, while they record it on purpose, kept as an editable
//! script that becomes a skill only once they save it. Only the kind of each action is kept, and
//! what a click landed on when the page can say so safely. What was typed, pasted or shown, the full
//! address and every picture stay out.

use std::fmt::Write;

use lynx_browser_protocol::message::{EditCommand, KeyKind, PageCommand};
use serde_json::{Value, json};
use url::Url;

use super::browser_error::BrowserError;

/// Most steps one hold keeps; past it the script says the recording stopped.
const MAX_STEPS: usize = 200;

/// The roles of elements a person clicks and a script may name. Text fields are not among them.
const CLICKABLE_ROLES: [&str; 7] = [
    "button", "link", "checkbox", "radio", "tab", "menuitem", "switch",
];

/// The longest name a script keeps for an element.
const MAX_NAME_CHARS: usize = 60;

/// Windows virtual-key codes of the keys a script names. Letters, digits and the rest are typing,
/// and stay unnamed.
const NAMED_KEYS: [(i32, &str); 13] = [
    (0x08, "Backspace"),
    (0x09, "Tab"),
    (0x0D, "Enter"),
    (0x1B, "Escape"),
    (0x21, "PageUp"),
    (0x22, "PageDown"),
    (0x23, "End"),
    (0x24, "Home"),
    (0x25, "ArrowLeft"),
    (0x26, "ArrowUp"),
    (0x27, "ArrowRight"),
    (0x28, "ArrowDown"),
    (0x2E, "Delete"),
];

/// The element a click landed on, as the page names it. `name` is None when the page's name could
/// not be kept safely; the role alone still says what was clicked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub role: String,
    pub name: Option<String>,
}

/// One thing the person did, with what a script needs to name it and nothing they entered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// The page the person started recording on, by its host only.
    Start(String),
    /// A click. Its target is filled in once the page has been asked what it is.
    Click(Option<Target>),
    Scroll,
    /// Text typed or composed. The text itself is not kept.
    Typing,
    /// A key that is not text: its name when the script names it.
    Key(Option<&'static str>),
    /// Cut, copy, paste, undo, redo or select all. What it moved is not kept.
    Edit(&'static str),
}

/// The step a command the person sent to the page stands for, or None when a script does not keep
/// it. Every command is listed, so a new one has to be decided here.
pub fn step_of(command: &PageCommand) -> Option<Step> {
    match command {
        PageCommand::MouseClick { pressed: true, .. } => Some(Step::Click(None)),
        PageCommand::MouseClick { pressed: false, .. } => None,
        PageCommand::MouseWheel { .. } => Some(Step::Scroll),
        PageCommand::Key {
            kind: KeyKind::Down,
            windows_code,
            ..
        } => Some(Step::Key(named_key(*windows_code))),
        PageCommand::Key {
            kind: KeyKind::Up, ..
        } => None,
        PageCommand::Text { .. } => Some(Step::Typing),
        PageCommand::Edit { command } => Some(Step::Edit(edit_name(command))),
        PageCommand::Navigate { .. }
        | PageCommand::Reload { .. }
        | PageCommand::Back
        | PageCommand::Forward
        | PageCommand::Stop
        | PageCommand::Resize { .. }
        | PageCommand::Visible { .. }
        | PageCommand::FrameRate { .. }
        | PageCommand::Find { .. }
        | PageCommand::StopFind { .. }
        | PageCommand::SetZoom { .. }
        | PageCommand::SetMuted { .. }
        | PageCommand::Focus { .. }
        | PageCommand::MouseMove { .. }
        | PageCommand::Cdp { .. } => None,
    }
}

/// The point a press lands on, for the page to say what is there.
pub fn press_point(command: &PageCommand) -> Option<(i32, i32)> {
    match command {
        PageCommand::MouseClick {
            x,
            y,
            pressed: true,
            ..
        } => Some((*x, *y)),
        _ => None,
    }
}

/// What the element at `point` is, when the page says so safely. `call` makes one DevTools call on
/// the page and returns its answer; the answers are only read, and nothing is acted on.
pub fn target_at(
    point: (i32, i32),
    mut call: impl FnMut(&str, Value) -> Result<Value, BrowserError>,
) -> Option<Target> {
    let (x, y) = point;
    let hit = call(
        "DOM.getNodeForLocation",
        json!({ "x": x, "y": y, "ignorePointerEventsNone": true }),
    )
    .ok()?;
    let node = hit.get("backendNodeId")?.as_i64()?;
    let answer = call(
        "Accessibility.getPartialAXTree",
        json!({ "backendNodeId": node, "fetchRelatives": false }),
    )
    .ok()?;
    let element = answer.get("nodes")?.as_array()?.first()?;
    let role = accessible_value(element, "role")?;
    if !CLICKABLE_ROLES.contains(&role) {
        return None;
    }
    let name = accessible_value(element, "name").and_then(safe_name);
    Some(Target {
        role: role.to_owned(),
        name,
    })
}

/// The string an accessibility node carries under `key`, such as its role or its name.
fn accessible_value<'a>(element: &'a Value, key: &str) -> Option<&'a str> {
    element.get(key)?.get("value")?.as_str()
}

/// A name a script may show: one short line, which is not an address, an email or a run of digits
/// that could be a number or a secret. Quotes are swapped so the name cannot end its own quoting.
fn safe_name(name: &str) -> Option<String> {
    let name = name.trim();
    let short = !name.is_empty() && name.chars().count() <= MAX_NAME_CHARS;
    let one_line = !name.chars().any(char::is_control);
    let plain = !name.contains('@') && !name.contains("://") && !has_digit_run(name, 4);
    (short && one_line && plain).then(|| {
        name.chars()
            .map(|c| if c == '"' || c == '`' { '\'' } else { c })
            .collect()
    })
}

fn has_digit_run(text: &str, length: usize) -> bool {
    let mut run = 0;
    for c in text.chars() {
        run = if c.is_ascii_digit() { run + 1 } else { 0 };
        if run >= length {
            return true;
        }
    }
    false
}

fn named_key(code: i32) -> Option<&'static str> {
    NAMED_KEYS
        .iter()
        .find(|(key, _)| *key == code)
        .map(|(_, name)| *name)
}

fn edit_name(command: &EditCommand) -> &'static str {
    match command {
        EditCommand::Undo => "Undo",
        EditCommand::Redo => "Redo",
        EditCommand::Cut => "Cut",
        EditCommand::Copy => "Copy",
        EditCommand::Paste => "Paste",
        EditCommand::SelectAll => "Select all",
    }
}

/// Fills in the target of the click at `index`, when that step is a click.
fn fill_target(steps: &mut [Step], index: usize, target: Target) {
    if let Some(Step::Click(slot)) = steps.get_mut(index) {
        *slot = Some(target);
    }
}

/// The steps of one recording, bounded. `hold` names the hold of the tab it was made in, so a late
/// answer from the page is kept only by that hold.
#[derive(Debug)]
pub struct Recording {
    hold: u64,
    steps: Vec<Step>,
    truncated: bool,
}

impl Recording {
    /// A recording that begins on `address`, in the hold `hold`. Only its host is kept.
    pub fn started_at(address: String, hold: u64) -> Self {
        let mut recording = Self {
            hold,
            steps: Vec::new(),
            truncated: false,
        };
        recording.push(Step::Start(host_of(&address)));
        recording
    }

    /// Keeps one step. Returns its index, or None once the recording is full.
    pub fn push(&mut self, step: Step) -> Option<usize> {
        if self.steps.len() < MAX_STEPS {
            self.steps.push(step);
            Some(self.steps.len() - 1)
        } else {
            self.truncated = true;
            None
        }
    }

    pub fn set_target(&mut self, hold: u64, index: usize, target: Target) {
        if self.hold == hold {
            fill_target(&mut self.steps, index, target);
        }
    }

    pub fn finish(self) -> Script {
        Script {
            hold: self.hold,
            steps: self.steps,
            truncated: self.truncated,
        }
    }
}

/// The steps of a stopped recording: numbered Markdown the person can edit before saving it.
#[derive(Debug)]
pub struct Script {
    hold: u64,
    steps: Vec<Step>,
    truncated: bool,
}

impl Script {
    pub fn set_target(&mut self, hold: u64, index: usize, target: Target) {
        if self.hold == hold {
            fill_target(&mut self.steps, index, target);
        }
    }

    pub fn to_markdown(&self) -> String {
        let mut text = String::from(
            "# Browser steps\n\nTyped, pasted and shown text, and pictures, were not kept.\n",
        );
        for (number, step) in self.steps.iter().enumerate() {
            let _ = write!(text, "\n{}. {}\n", number + 1, line_of(step));
        }
        if self.truncated {
            let _ = write!(text, "\nThe recording stopped after {MAX_STEPS} steps.\n");
        }
        text
    }
}

fn line_of(step: &Step) -> String {
    match step {
        Step::Start(host) if host.is_empty() => "Open a page".to_owned(),
        Step::Start(host) => format!("Open {host}"),
        Step::Click(None) => "Click".to_owned(),
        Step::Click(Some(Target { role, name: None })) => format!("Click a {role}"),
        Step::Click(Some(Target {
            role,
            name: Some(name),
        })) => format!("Click the {role} \"{name}\""),
        Step::Scroll => "Scroll".to_owned(),
        Step::Typing => "Type (text not kept)".to_owned(),
        Step::Key(Some(name)) => format!("Press {name}"),
        Step::Key(None) => "Press a key (not kept)".to_owned(),
        Step::Edit(name) => format!("{name} (content not kept)"),
    }
}

/// The host of an address, with no user, port, path or query: what a script may name.
fn host_of(address: &str) -> String {
    Url::parse(address)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(kind: KeyKind, windows_code: i32) -> PageCommand {
        PageCommand::Key {
            kind,
            windows_code,
            native_code: 0,
            modifiers: 0,
            character: 0,
        }
    }

    /// Answers DevTools calls from a fixed list; any other method fails, as an engine would.
    fn fake(
        answers: Vec<(&'static str, Value)>,
    ) -> impl FnMut(&str, Value) -> Result<Value, BrowserError> {
        move |method, _params| {
            answers
                .iter()
                .find(|(name, _)| *name == method)
                .map(|(_, value)| value.clone())
                .ok_or(BrowserError::PageTimeout)
        }
    }

    fn element(role: &str, name: &str) -> Value {
        json!({ "nodes": [{ "role": { "type": "role", "value": role }, "name": { "type": "computedString", "value": name } }] })
    }

    fn hit() -> (&'static str, Value) {
        ("DOM.getNodeForLocation", json!({ "backendNodeId": 7 }))
    }

    #[test]
    fn what_was_typed_or_pasted_is_never_kept() {
        let mut recording = Recording::started_at("https://example.com/".to_owned(), 1);
        recording.push(
            step_of(&PageCommand::Text {
                text: "hunter2".to_owned(),
            })
            .unwrap(),
        );
        recording.push(
            step_of(&PageCommand::Edit {
                command: EditCommand::Paste,
            })
            .unwrap(),
        );

        let text = recording.finish().to_markdown();
        assert!(!text.contains("hunter2"), "{text}");
        assert!(text.contains("2. Type (text not kept)\n"), "{text}");
        assert!(text.contains("3. Paste (content not kept)\n"), "{text}");
    }

    #[test]
    fn named_keys_are_kept_and_other_keys_are_not() {
        assert_eq!(
            step_of(&key(KeyKind::Down, 0x0D)),
            Some(Step::Key(Some("Enter")))
        );
        assert_eq!(step_of(&key(KeyKind::Down, 0x41)), Some(Step::Key(None)));
        assert_eq!(
            step_of(&key(KeyKind::Up, 0x0D)),
            None,
            "a release changes nothing"
        );
    }

    #[test]
    fn the_address_keeps_only_its_host() {
        let text = Recording::started_at(
            "https://user:pw@example.com:8443/a/b?token=secret#x".to_owned(),
            1,
        )
        .finish()
        .to_markdown();
        assert!(text.contains("1. Open example.com\n"), "{text}");
        for hidden in ["token", "secret", "pw", "/a/b", "8443"] {
            assert!(!text.contains(hidden), "{hidden} leaked: {text}");
        }
        let blank = Recording::started_at("about:blank".to_owned(), 1)
            .finish()
            .to_markdown();
        assert!(blank.contains("1. Open a page\n"), "{blank}");
    }

    #[test]
    fn a_hold_keeps_at_most_the_limit_and_says_so() {
        let mut recording = Recording::started_at("https://example.com/".to_owned(), 1);
        for _ in 0..MAX_STEPS {
            recording.push(Step::Click(None));
        }
        let text = recording.finish().to_markdown();
        assert_eq!(text.matches("Click\n").count(), MAX_STEPS - 1, "{text}");
        assert!(text.contains("stopped after 200 steps"), "{text}");
    }

    #[test]
    fn releases_and_page_commands_are_not_kept() {
        let release = PageCommand::MouseClick {
            x: 1,
            y: 1,
            button: lynx_browser_protocol::message::MouseButton::Left,
            pressed: false,
            clicks: 1,
            modifiers: 0,
        };
        assert_eq!(step_of(&release), None);
        assert_eq!(press_point(&release), None);
        assert_eq!(step_of(&PageCommand::Focus { focused: true }), None);
        assert_eq!(
            step_of(&PageCommand::Navigate {
                url: "https://example.com/".to_owned()
            }),
            None
        );
    }

    #[test]
    fn a_button_the_page_names_is_kept_by_role_and_name() {
        let answers = fake(vec![
            hit(),
            ("Accessibility.getPartialAXTree", element("button", "Save")),
        ]);
        let target = target_at((4, 5), answers);
        assert_eq!(
            target,
            Some(Target {
                role: "button".to_owned(),
                name: Some("Save".to_owned())
            })
        );
    }

    #[test]
    fn a_text_field_is_never_named_at_all() {
        let answers = fake(vec![
            hit(),
            (
                "Accessibility.getPartialAXTree",
                element("textbox", "Password"),
            ),
        ]);
        assert_eq!(target_at((4, 5), answers), None);
    }

    #[test]
    fn a_name_that_may_hold_an_address_or_a_number_is_left_out() {
        for name in ["ana@example.com", "Order 4821", "https://example.com/x", ""] {
            let answers = fake(vec![
                hit(),
                ("Accessibility.getPartialAXTree", element("link", name)),
            ]);
            assert_eq!(
                target_at((4, 5), answers),
                Some(Target {
                    role: "link".to_owned(),
                    name: None
                }),
                "{name:?} keeps only the role"
            );
        }
    }

    #[test]
    fn a_page_that_answers_nothing_gives_no_target() {
        assert_eq!(target_at((4, 5), fake(vec![])), None, "the hit test fails");
        let no_node = fake(vec![("DOM.getNodeForLocation", json!({}))]);
        assert_eq!(target_at((4, 5), no_node), None, "no node under the point");
        let no_element = fake(vec![
            hit(),
            ("Accessibility.getPartialAXTree", json!({ "nodes": [] })),
        ]);
        assert_eq!(target_at((4, 5), no_element), None, "no accessible element");
    }

    #[test]
    fn a_filled_target_is_written_into_the_script_only_for_its_hold() {
        let mut recording = Recording::started_at("https://example.com/".to_owned(), 3);
        let index = recording.push(Step::Click(None)).unwrap();
        let save = Target {
            role: "button".to_owned(),
            name: Some("Save".to_owned()),
        };
        recording.set_target(2, index, save.clone());
        assert!(
            !recording.finish().to_markdown().contains("Save"),
            "another hold does not fill it"
        );

        let mut recording = Recording::started_at("https://example.com/".to_owned(), 3);
        let index = recording.push(Step::Click(None)).unwrap();
        recording.set_target(3, index, save);
        let text = recording.finish().to_markdown();
        assert!(text.contains("2. Click the button \"Save\"\n"), "{text}");
    }

    #[test]
    fn quotes_in_a_name_cannot_end_its_quoting() {
        let answers = fake(vec![
            hit(),
            (
                "Accessibility.getPartialAXTree",
                element("link", "Say \"hi\""),
            ),
        ]);
        let target = target_at((4, 5), answers).unwrap();
        assert_eq!(target.name.as_deref(), Some("Say 'hi'"));
    }
}
