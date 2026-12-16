//! Device capabilities exposed to the CLI and used by the service: screenshot, UIAutomator,
//! APK install, app launch and bounded logcat. All arguments are validated before adb runs.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::emulator::error::EmulatorError;
use crate::emulator::process::{
    TIMEOUT_INSTALL, TIMEOUT_LAUNCH, TIMEOUT_LOGCAT, TIMEOUT_QUERY, TIMEOUT_SCREENSHOT,
    TIMEOUT_UI_DUMP, ensure_adb_ok, ensure_adb_ok_checked, failure_detail, run_adb, run_adb_os,
};
use crate::emulator::types::{
    EmulatorAccessibilityBounds, EmulatorAccessibilityNode, EmulatorLogEntry,
};
use crate::emulator::validation::{
    validate_activity, validate_log_filter, validate_package, validate_serial,
};

const UI_DUMP_ATTEMPTS: u32 = 3;
const UI_DUMP_RETRY_DELAY: Duration = Duration::from_millis(200);
const UI_DUMP_TOTAL_TIMEOUT: Duration = Duration::from_secs(30);
const UI_DUMP_CLEANUP_TIMEOUT: Duration = Duration::from_secs(1);
const UI_DUMP_TRANSIENT_ERROR: &str = "null root node returned by uitestautomationbridge";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CurrentApp {
    pub package: String,
    pub activity: String,
}

/// Returns the current screen as PNG bytes.
pub fn screenshot_png(adb: &Path, serial: &str) -> Result<Vec<u8>, EmulatorError> {
    validate_serial(serial)?;
    let output = run_adb(
        adb,
        &["-s", serial, "exec-out", "screencap", "-p"],
        TIMEOUT_SCREENSHOT,
        "adb screencap",
    )?;
    ensure_adb_ok(&output, "adb screencap")?;
    if output.stdout.len() < 8 || &output.stdout[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err(EmulatorError::Output(
            "screencap did not return a PNG image".to_owned(),
        ));
    }
    Ok(output.stdout)
}

/// Dumps the UIAutomator hierarchy to an exclusive temporary file and returns its XML.
/// The temporary file is removed on success and on every failure path.
pub fn dump_accessibility_xml(adb: &Path, serial: &str) -> Result<String, EmulatorError> {
    let deadline = Instant::now() + UI_DUMP_TOTAL_TIMEOUT;
    dump_accessibility_xml_until(adb, serial, deadline)
}

fn dump_accessibility_xml_until(
    adb: &Path,
    serial: &str,
    deadline: Instant,
) -> Result<String, EmulatorError> {
    validate_serial(serial)?;
    let dump_path = format!("/sdcard/lynx-ui-{}.xml", uuid::Uuid::new_v4().simple());
    let result = (|| -> Result<String, EmulatorError> {
        let mut attempts = 0u32;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(EmulatorError::TimedOut("uiautomator dump".to_owned()));
            }
            let output = run_adb(
                adb,
                &[
                    "-s",
                    serial,
                    "shell",
                    "uiautomator",
                    "dump",
                    dump_path.as_str(),
                ],
                remaining.min(TIMEOUT_UI_DUMP),
                "uiautomator dump",
            )?;
            let dump_text = format!(
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
            .to_ascii_lowercase();
            if dump_text.contains(UI_DUMP_TRANSIENT_ERROR) {
                attempts += 1;
                if attempts >= UI_DUMP_ATTEMPTS {
                    return Err(EmulatorError::AdbFailed {
                        operation: "uiautomator dump".to_owned(),
                        detail: failure_detail(&output),
                    });
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(EmulatorError::TimedOut("uiautomator dump".to_owned()));
                }
                std::thread::sleep(UI_DUMP_RETRY_DELAY.min(remaining));
                continue;
            }
            ensure_adb_ok(&output, "uiautomator dump")?;
            if dump_text.contains("error") {
                return Err(EmulatorError::AdbFailed {
                    operation: "uiautomator dump".to_owned(),
                    detail: failure_detail(&output),
                });
            }
            break;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(EmulatorError::TimedOut("uiautomator dump".to_owned()));
        }
        let xml = run_adb(
            adb,
            &["-s", serial, "exec-out", "cat", dump_path.as_str()],
            remaining.min(TIMEOUT_UI_DUMP),
            "read uiautomator dump",
        )?;
        ensure_adb_ok(&xml, "read uiautomator dump")?;
        let text = String::from_utf8(xml.stdout)
            .map_err(|_| EmulatorError::Output("uiautomator XML is not UTF-8".to_owned()))?;
        if text.trim().is_empty() || !text.contains('<') {
            return Err(EmulatorError::Output(
                "uiautomator returned an empty hierarchy".to_owned(),
            ));
        }
        Ok(text)
    })();
    let remaining = deadline.saturating_duration_since(Instant::now());
    let cleanup_timeout = if remaining.is_zero() {
        UI_DUMP_CLEANUP_TIMEOUT
    } else {
        remaining.min(UI_DUMP_CLEANUP_TIMEOUT)
    };
    let cleanup = format!("rm -f {dump_path}");
    let _ = run_adb(
        adb,
        &["-s", serial, "shell", cleanup.as_str()],
        cleanup_timeout,
        "remove uiautomator dump",
    );
    result
}

/// Dumps and parses the UIAutomator hierarchy within `timeout`.
pub(crate) fn dump_accessibility_tree_within(
    adb: &Path,
    serial: &str,
    timeout: Duration,
) -> Result<EmulatorAccessibilityNode, EmulatorError> {
    let deadline = Instant::now() + timeout;
    let xml = dump_accessibility_xml_until(adb, serial, deadline)?;
    parse_accessibility_xml(&xml)
}

/// Dumps and parses the UIAutomator hierarchy.
pub fn dump_accessibility_tree(
    adb: &Path,
    serial: &str,
) -> Result<EmulatorAccessibilityNode, EmulatorError> {
    let xml = dump_accessibility_xml(adb, serial)?;
    parse_accessibility_xml(&xml)
}

pub fn parse_accessibility_xml(xml: &str) -> Result<EmulatorAccessibilityNode, EmulatorError> {
    let mut parser = XmlParser::new(xml);
    let root = parser.parse_document()?;
    let top_level = if root.tag == "node" {
        vec![map_ax_node(&root)]
    } else {
        root.children
            .iter()
            .filter(|child| child.tag == "node")
            .map(map_ax_node)
            .collect()
    };
    Ok(EmulatorAccessibilityNode {
        children: top_level,
        ..Default::default()
    })
}

fn map_ax_node(element: &XmlElement) -> EmulatorAccessibilityNode {
    let attrs = &element.attributes;
    let attr = |key: &str| {
        attrs
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
            .filter(|value| !value.is_empty())
    };
    let boolean = |key: &str| {
        attrs
            .iter()
            .find(|(name, _)| name == key)
            .and_then(|(_, value)| match value.as_str() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            })
    };
    EmulatorAccessibilityNode {
        class_name: attr("class"),
        text: attr("text"),
        resource_id: attr("resource-id"),
        content_desc: attr("content-desc"),
        package_name: attr("package"),
        clickable: boolean("clickable"),
        enabled: boolean("enabled"),
        focused: boolean("focused"),
        scrollable: boolean("scrollable"),
        bounds: attr("bounds").and_then(|value| parse_bounds(&value)),
        children: element
            .children
            .iter()
            .filter(|child| child.tag == "node")
            .map(map_ax_node)
            .collect(),
    }
}

fn parse_bounds(value: &str) -> Option<EmulatorAccessibilityBounds> {
    let trimmed = value.trim();
    let rest = trimmed.strip_prefix('[')?;
    let (left, rest) = rest.split_once(',')?;
    let (top, rest) = rest.split_once(']')?;
    let rest = rest.strip_prefix('[')?;
    let (right, rest) = rest.split_once(',')?;
    let bottom = rest.strip_suffix(']')?;
    Some(EmulatorAccessibilityBounds {
        left: left.trim().parse().ok()?,
        top: top.trim().parse().ok()?,
        right: right.trim().parse().ok()?,
        bottom: bottom.trim().parse().ok()?,
    })
}

/// Installs an APK with a validated absolute path. `reinstall` adds `-r`.
pub fn install_apk(
    adb: &Path,
    serial: &str,
    apk_path: &Path,
    reinstall: bool,
) -> Result<(), EmulatorError> {
    validate_serial(serial)?;
    let absolute: PathBuf = if apk_path.is_absolute() {
        apk_path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| EmulatorError::Process(error.to_string()))?
            .join(apk_path)
    };
    if !absolute.is_file() {
        return Err(EmulatorError::InvalidArgument(format!(
            "APK file not found: {}",
            absolute.display()
        )));
    }
    let mut args: Vec<OsString> = vec![
        OsString::from("-s"),
        OsString::from(serial),
        OsString::from("install"),
    ];
    if reinstall {
        args.push(OsString::from("-r"));
    }
    args.push(absolute.into_os_string());
    let output = run_adb_os(adb, &args, TIMEOUT_INSTALL, "adb install")?;
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
    .to_ascii_lowercase();
    if !output.status.success() || text.contains("failure") || text.contains("error") {
        return Err(EmulatorError::AdbFailed {
            operation: "adb install".to_owned(),
            detail: failure_detail(&output),
        });
    }
    Ok(())
}

/// Launches a package's activity (or its default launcher activity with monkey).
pub fn launch_app(
    adb: &Path,
    serial: &str,
    package: &str,
    activity: Option<&str>,
) -> Result<(), EmulatorError> {
    validate_serial(serial)?;
    validate_package(package)?;
    let output = if let Some(activity) = activity {
        validate_activity(activity)?;
        let component = format!("{package}/{activity}");
        run_adb(
            adb,
            &["-s", serial, "shell", "am", "start", "-n", &component],
            TIMEOUT_LAUNCH,
            "adb am start",
        )?
    } else {
        run_adb(
            adb,
            &[
                "-s",
                serial,
                "shell",
                "monkey",
                "-p",
                package,
                "-c",
                "android.intent.category.LAUNCHER",
                "1",
            ],
            TIMEOUT_LAUNCH,
            "adb monkey",
        )?
    };
    ensure_adb_ok_checked(&output, "adb launch app", true)?;
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
    .to_ascii_lowercase();
    if text.contains("no activities found") || text.contains("does not exist") {
        return Err(EmulatorError::AdbFailed {
            operation: "adb launch app".to_owned(),
            detail: failure_detail(&output),
        });
    }
    Ok(())
}

/// Lists installed Android package names from `pm list packages`.
pub(crate) fn list_apps(adb: &Path, serial: &str) -> Result<Vec<String>, EmulatorError> {
    validate_serial(serial)?;
    let output = run_adb(
        adb,
        &["-s", serial, "shell", "pm", "list", "packages"],
        TIMEOUT_QUERY,
        "adb pm list packages",
    )?;
    ensure_adb_ok(&output, "adb pm list packages")?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut packages: Vec<String> = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix("package:"))
        .map(str::trim)
        .filter(|package| !package.is_empty())
        .map(str::to_owned)
        .collect();
    packages.sort();
    packages.dedup();
    Ok(packages)
}

/// Reads the foreground app and activity from `dumpsys`.
pub(crate) fn current_app(adb: &Path, serial: &str) -> Result<CurrentApp, EmulatorError> {
    validate_serial(serial)?;
    let mut last_error = None;
    let mut saw_success = false;
    for (args, operation) in [
        (
            vec!["-s", serial, "shell", "dumpsys", "activity", "activities"],
            "adb dumpsys activity",
        ),
        (
            vec!["-s", serial, "shell", "dumpsys", "window"],
            "adb dumpsys window",
        ),
    ] {
        match run_adb(adb, &args, TIMEOUT_QUERY, operation) {
            Ok(output) => {
                if let Err(error) = ensure_adb_ok(&output, operation) {
                    last_error = Some(error);
                    continue;
                }
                saw_success = true;
                let text = String::from_utf8_lossy(&output.stdout);
                if let Some(app) = parse_current_app(&text) {
                    return Ok(app);
                }
            }
            Err(error) => last_error = Some(error),
        }
    }
    if saw_success {
        return Err(EmulatorError::Output(
            "could not determine the current app".to_owned(),
        ));
    }
    Err(last_error
        .unwrap_or_else(|| EmulatorError::Output("could not determine the current app".to_owned())))
}

pub(crate) fn parse_current_app(text: &str) -> Option<CurrentApp> {
    for marker in [
        "topResumedActivity",
        "mResumedActivity",
        "ResumedActivity",
        "mFocusedApp",
        "mCurrentFocus",
    ] {
        for line in text.lines().filter(|line| line.contains(marker)) {
            if let Some(app) = component_from_line(line) {
                return Some(app);
            }
        }
    }
    None
}

fn component_from_line(line: &str) -> Option<CurrentApp> {
    for raw in line.split_whitespace() {
        let token = raw.trim_matches(|character: char| {
            !(character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '/' | '$'))
        });
        let Some((package, activity)) = token.split_once('/') else {
            continue;
        };
        if package.is_empty()
            || activity.is_empty()
            || !package
                .chars()
                .next()
                .is_some_and(|character| character.is_ascii_alphabetic())
            || !package.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '.' | '_')
            })
            || !activity.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '$')
            })
        {
            continue;
        }
        return Some(CurrentApp {
            package: package.to_owned(),
            activity: activity.to_owned(),
        });
    }
    None
}

/// Force-stops and relaunches a validated package without clearing its data.
pub(crate) fn restart_app(adb: &Path, serial: &str, package: &str) -> Result<(), EmulatorError> {
    validate_serial(serial)?;
    validate_package(package)?;
    let output = run_adb(
        adb,
        &["-s", serial, "shell", "am", "force-stop", package],
        TIMEOUT_LAUNCH,
        "adb am force-stop",
    )?;
    ensure_adb_ok_checked(&output, "adb am force-stop", true)?;
    launch_app(adb, serial, package, None)
}

/// Reads a bounded logcat dump: 1..=5000 lines (default 200) and at most 16 validated filters.
pub fn logcat(
    adb: &Path,
    serial: &str,
    lines: Option<u32>,
    filters: Option<&[String]>,
) -> Result<Vec<EmulatorLogEntry>, EmulatorError> {
    validate_serial(serial)?;
    let lines = lines.unwrap_or(200);
    if lines == 0 {
        return Err(EmulatorError::InvalidArgument(
            "log lines must be positive".to_owned(),
        ));
    }
    let lines = lines.min(5000).to_string();
    let filters = filters.unwrap_or(&[]);
    if filters.len() > 16 {
        return Err(EmulatorError::InvalidArgument(
            "at most 16 logcat filters are allowed".to_owned(),
        ));
    }
    for filter in filters {
        validate_log_filter(filter)?;
    }
    let mut args = vec![
        "-s".to_owned(),
        serial.to_owned(),
        "logcat".to_owned(),
        "-d".to_owned(),
        "-v".to_owned(),
        "threadtime".to_owned(),
        "-t".to_owned(),
        lines,
    ];
    args.extend(filters.iter().cloned());
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = run_adb(adb, &arg_refs, TIMEOUT_LOGCAT, "adb logcat")?;
    ensure_adb_ok(&output, "adb logcat")?;
    let text = String::from_utf8_lossy(&output.stdout);
    let text = truncate_chars(&text, 1_048_576);
    Ok(text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(parse_logcat_line)
        .collect())
}

fn truncate_chars(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

pub fn parse_logcat_line(line: &str) -> EmulatorLogEntry {
    let trimmed = line.trim();
    let fallback = EmulatorLogEntry {
        timestamp: None,
        pid: None,
        tid: None,
        level: None,
        tag: None,
        message: trimmed.to_owned(),
    };
    let mut rest = trimmed;
    let Some(date) = take_token(&mut rest) else {
        return fallback;
    };
    if date.len() != 5 || !date.contains('-') {
        return fallback;
    }
    let Some(time) = take_token(&mut rest) else {
        return fallback;
    };
    if !time.contains(':') || !time.contains('.') {
        return fallback;
    }
    let Some(pid) = take_token(&mut rest).and_then(|token| token.parse::<u32>().ok()) else {
        return fallback;
    };
    let Some(tid) = take_token(&mut rest).and_then(|token| token.parse::<u32>().ok()) else {
        return fallback;
    };
    let Some(level) = take_token(&mut rest) else {
        return fallback;
    };
    let Some((tag, message)) = rest.split_once(':') else {
        return fallback;
    };
    EmulatorLogEntry {
        timestamp: Some(format!("{date} {time}")),
        pid: Some(pid),
        tid: Some(tid),
        level: Some(level.to_owned()),
        tag: Some(tag.trim().to_owned()),
        message: message.trim().to_owned(),
    }
}

fn take_token<'a>(rest: &mut &'a str) -> Option<&'a str> {
    let trimmed = rest.trim_start();
    if trimmed.is_empty() {
        *rest = trimmed;
        return None;
    }
    let (token, tail) = match trimmed.find(char::is_whitespace) {
        Some(index) => (&trimmed[..index], &trimmed[index..]),
        None => (trimmed, ""),
    };
    *rest = tail;
    Some(token)
}

#[derive(Debug)]
struct XmlElement {
    tag: String,
    attributes: Vec<(String, String)>,
    children: Vec<XmlElement>,
}

struct XmlParser<'a> {
    input: &'a str,
    bytes: &'a [u8],
    position: usize,
}

impl<'a> XmlParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            input,
            bytes: input.as_bytes(),
            position: 0,
        }
    }

    fn fail(&self, message: &str) -> EmulatorError {
        EmulatorError::Output(format!("{message} at offset {}", self.position))
    }

    fn at_end(&self) -> bool {
        self.position >= self.bytes.len()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.position).copied()
    }

    fn starts_with(&self, token: &str) -> bool {
        self.bytes
            .get(self.position..)
            .is_some_and(|rest| rest.starts_with(token.as_bytes()))
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.position += 1;
        }
    }

    fn skip_until(&mut self, token: &str, label: &str) -> Result<(), EmulatorError> {
        let start = self.position + token.len();
        let Some(offset) = self.input[start..].find(token) else {
            return Err(self.fail(&format!("unterminated {label}")));
        };
        self.position = start + offset + token.len();
        Ok(())
    }

    fn skip_prolog(&mut self) -> Result<(), EmulatorError> {
        loop {
            self.skip_whitespace();
            if self.at_end() {
                return Ok(());
            }
            if self.starts_with("<?") {
                self.position += 2;
                self.skip_until("?>", "processing instruction")?;
            } else if self.starts_with("<!--") {
                self.position += 4;
                self.skip_until("-->", "comment")?;
            } else if self.starts_with("<!") {
                self.position += 2;
                self.skip_until(">", "declaration")?;
            } else {
                return Ok(());
            }
        }
    }

    fn read_name(&mut self) -> String {
        let start = self.position;
        while let Some(byte) = self.peek() {
            if byte.is_ascii_whitespace()
                || matches!(byte, b'=' | b'/' | b'>' | b'<' | b'"' | b'\'')
            {
                break;
            }
            self.position += 1;
        }
        self.input[start..self.position].to_owned()
    }

    fn parse_document(&mut self) -> Result<XmlElement, EmulatorError> {
        self.skip_prolog()?;
        if self.peek() != Some(b'<') {
            return Err(self.fail("no root element found"));
        }
        self.parse_element()
    }

    fn parse_element(&mut self) -> Result<XmlElement, EmulatorError> {
        if self.peek() != Some(b'<') {
            return Err(self.fail("expected an element"));
        }
        self.position += 1;
        let tag = self.read_name();
        if tag.is_empty() {
            return Err(self.fail("expected a tag name"));
        }
        let mut attributes = Vec::new();
        loop {
            self.skip_whitespace();
            if self.at_end() {
                return Err(self.fail("unterminated start tag"));
            }
            if self.peek() == Some(b'/') {
                if self.bytes.get(self.position + 1) != Some(&b'>') {
                    return Err(self.fail("malformed self-closing tag"));
                }
                self.position += 2;
                return Ok(XmlElement {
                    tag,
                    attributes,
                    children: Vec::new(),
                });
            }
            if self.peek() == Some(b'>') {
                self.position += 1;
                break;
            }
            let name = self.read_name();
            if name.is_empty() {
                return Err(self.fail("expected an attribute name"));
            }
            self.skip_whitespace();
            if self.peek() != Some(b'=') {
                return Err(self.fail("expected '=' after an attribute name"));
            }
            self.position += 1;
            self.skip_whitespace();
            let quote = match self.peek() {
                Some(quote @ (b'"' | b'\'')) => quote,
                _ => return Err(self.fail("expected a quoted attribute value")),
            };
            self.position += 1;
            let start = self.position;
            while let Some(byte) = self.peek() {
                if byte == quote {
                    break;
                }
                self.position += 1;
            }
            if self.peek() != Some(quote) {
                return Err(self.fail("unterminated attribute value"));
            }
            let value = decode_entities(&self.input[start..self.position]);
            self.position += 1;
            attributes.push((name, value));
        }
        self.parse_children(tag, attributes)
    }

    fn parse_children(
        &mut self,
        tag: String,
        attributes: Vec<(String, String)>,
    ) -> Result<XmlElement, EmulatorError> {
        let mut children = Vec::new();
        loop {
            if self.at_end() {
                return Err(self.fail(&format!("unterminated element <{tag}>")));
            }
            if self.peek() != Some(b'<') {
                while let Some(byte) = self.peek() {
                    if byte == b'<' {
                        break;
                    }
                    self.position += 1;
                }
                continue;
            }
            if self.starts_with("</") {
                self.position += 2;
                let close_name = self.read_name();
                self.skip_whitespace();
                if self.peek() != Some(b'>') {
                    return Err(self.fail("malformed end tag"));
                }
                self.position += 1;
                if close_name != tag {
                    return Err(
                        self.fail(&format!("mismatched end tag </{close_name}> for <{tag}>"))
                    );
                }
                return Ok(XmlElement {
                    tag,
                    attributes,
                    children,
                });
            }
            if self.starts_with("<!--") {
                self.position += 4;
                self.skip_until("-->", "comment")?;
            } else if self.starts_with("<![CDATA[") {
                self.position += 9;
                self.skip_until("]]>", "CDATA section")?;
            } else if self.starts_with("<?") {
                self.position += 2;
                self.skip_until("?>", "processing instruction")?;
            } else {
                children.push(self.parse_element()?);
            }
        }
    }
}

fn decode_entities(value: &str) -> String {
    if !value.contains('&') {
        return value.to_owned();
    }
    let mut output = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '&' {
            output.push(ch);
            continue;
        }
        let mut entity = String::new();
        let mut closed = false;
        while let Some(next) = chars.next() {
            if next == ';' {
                closed = true;
                break;
            }
            if entity.len() > 12 {
                break;
            }
            entity.push(next);
        }
        if !closed {
            output.push('&');
            output.push_str(&entity);
            continue;
        }
        let decoded = match entity.as_str() {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => {
                entity[1..].parse::<u32>().ok().and_then(char::from_u32)
            }
            _ => None,
        };
        match decoded {
            Some(decoded) => output.push(decoded),
            None => {
                output.push('&');
                output.push_str(&entity);
                output.push(';');
            }
        }
    }
    output
}
