use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use specta::Type;

use crate::agents::harness::{HarnessId, harness_name, harness_named};
use crate::browser::AgentBrowserAccess;

pub const DEFAULT_FONT_SIZE: u8 = 13;
pub const MIN_FONT_SIZE: u8 = 8;
pub const MAX_FONT_SIZE: u8 = 32;
pub const DEFAULT_SCROLLBACK: u32 = 5_000;
pub const MAX_SCROLLBACK: u32 = 100_000;
pub const MAX_LAUNCH_ARGUMENTS_CHARS: usize = 500;
pub const MAX_COMMIT_INSTRUCTIONS_CHARS: usize = 4_000;
pub const MAX_ALLOWED_SITES: usize = 50;
pub const MAX_SITE_CHARS: usize = 253;

/// What a bell from a program does. Sound is left out: the terminal engine only reports the bell.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum BellStyle {
    None,
    #[default]
    Visual,
}

/// Themes the terminal can use. `Default` is the look the app has always had. A theme
/// gives the background; its text palette can also be used for the text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ColorScheme {
    #[default]
    Default,
    Light,
    SolarizedDark,
    SolarizedLight,
    Dracula,
    Nord,
    CatppuccinLatte,
    CatppuccinFrappe,
    CatppuccinMacchiato,
    CatppuccinMocha,
    GruvboxDark,
    OneDark,
    TokyoNight,
    Monokai,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalConfig {
    /// CSS font list tried before the bundled fonts; `None` uses the bundled ones.
    pub font_family: Option<String>,
    pub font_size: u8,
    /// Program for new terminals; `None` uses the user's login shell.
    pub shell: Option<String>,
    /// Lines of history kept per terminal.
    pub scrollback: u32,
    /// Copies a selection to the clipboard as soon as the mouse is released.
    pub copy_on_select: bool,
    /// Runs terminals in the PTY daemon, which keeps them when the app closes. Off, they end with it.
    pub pty_daemon: bool,
    pub bell: BellStyle,
    /// macOS only: the Option key sends Meta, which Emacs and readline shortcuts expect.
    pub mac_option_is_meta: bool,
    /// Closes the tab when its program exits, instead of keeping the last output.
    pub close_on_exit: bool,
    /// Asks before closing a tab whose process is alive, an idle shell included.
    pub confirm_close: bool,
    /// The theme: its background is the terminal's background.
    pub color_scheme: ColorScheme,
    /// Theme whose text palette (text colour and ANSI colours) the text uses; `None` uses `color_scheme`'s.
    pub text_color_scheme: Option<ColorScheme>,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            font_family: None,
            font_size: DEFAULT_FONT_SIZE,
            shell: None,
            scrollback: DEFAULT_SCROLLBACK,
            copy_on_select: false,
            pty_daemon: false,
            bell: BellStyle::default(),
            mac_option_is_meta: false,
            close_on_exit: false,
            confirm_close: false,
            color_scheme: ColorScheme::default(),
            text_color_scheme: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorktreesConfig {
    /// Folder that holds new worktrees, grouped by repository; `None` puts them
    /// next to each repository. A leading `~` means the home folder.
    pub directory: Option<String>,
}

/// How every agent starts, in a new terminal or a new conversation: `Manual` keeps its permission
/// prompts, and `Yolo` adds each agent's own flag that skips them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LaunchMode {
    Manual,
    #[default]
    Yolo,
}

/// How hard an agent thinks. Each agent's launch line maps it to its own flag; agents without one ignore it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AgentEffort {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

/// How agents are started from a new terminal.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentsConfig {
    pub launch_mode: LaunchMode,
    /// Arguments typed after an agent's command when a terminal starts it. An agent is in this map
    /// when its arguments are on; an empty text means on, with no arguments of its own.
    pub launch_arguments: BTreeMap<HarnessId, String>,
}

pub use lynx_core::changes::draft_preferences::{CommitMessageAgent, CommitMessageStyle};

/// Git settings: which agent writes the commit message, and how it should write it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitConfig {
    pub commit_message_agent: CommitMessageAgent,
    pub commit_message_style: CommitMessageStyle,
    /// The text used when the style is `Custom`. `None` means no text of its own.
    pub commit_message_instructions: Option<String>,
}

/// How the worktree's main area is drawn. Switching never ends anything that is running.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LayoutMode {
    #[default]
    Canvas,
    Chat,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LayoutConfig {
    pub mode: LayoutMode,
}

/// Orchestration: a coordinator agent starts workers for its tasks. Off until the user turns it on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OrchestrationConfig {
    pub enabled: bool,
    /// Close a worker's terminal once it has reported, so the sidebar keeps only live work.
    pub release_finished_workers: bool,
}

/// When Lynx sends a system notification, while the window is not in front.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct NotificationsConfig {
    /// An agent finished its work.
    pub on_done: bool,
    /// An agent is waiting for an answer or a permission.
    pub on_needs_you: bool,
    /// A new version of Lynx is out.
    pub on_update: bool,
}

impl Default for NotificationsConfig {
    fn default() -> Self {
        Self {
            on_done: true,
            on_needs_you: true,
            on_update: true,
        }
    }
}

/// How Lynx looks for new versions of itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdatesConfig {
    /// Look for a new version when Lynx starts and every few hours. Checking by hand always works.
    pub check_automatically: bool,
}

impl Default for UpdatesConfig {
    fn default() -> Self {
        Self {
            check_automatically: true,
        }
    }
}

/// What agents may do in Lynx's browser.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BrowserConfig {
    pub agent_access: AgentBrowserAccess,
    /// Sites agents may visit, each covering its subdomains. Empty means any site.
    pub allowed_sites: Vec<String>,
    /// Whether an agent may evaluate scripts in a page. Off unless the person turns it on.
    pub agent_evaluate: bool,
    /// Whether an agent may upload a file into a page. Off unless the person turns it on.
    pub agent_upload: bool,
    /// Whether an agent may download a file from a page. Off unless the person turns it on.
    pub agent_download: bool,
}

/// How the footer shows a plan's share: the percentage used, or what is left.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum UsageDisplay {
    #[default]
    Used,
    Remaining,
}

/// How much of each plan the footer shows: a percentage per plan, or every window with its bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum UsageLayout {
    #[default]
    Compact,
    Detailed,
}

pub const DEFAULT_USAGE_WARN_AT: u8 = 75;
pub const DEFAULT_USAGE_CRITICAL_AT: u8 = 90;
/// The plans whose limits Lynx reads. Settings offer these and no others.
pub const USAGE_PROVIDERS: [HarnessId; 2] = [HarnessId::Claude, HarnessId::Codex];

/// Plan limits in the footer: whether they show, which plans, how a share reads, and when a bar warns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UsageConfig {
    /// Off also stops Lynx from reading the limits at all.
    pub visible: bool,
    /// The plans to show, in order.
    pub providers: Vec<HarnessId>,
    /// Whether each plan's name shows beside its mark. Off leaves the mark, the bar and the number.
    pub show_names: bool,
    pub display: UsageDisplay,
    pub layout: UsageLayout,
    /// From this share used, a bar warns. Between 1 and 99.
    pub warn_at: u8,
    /// From this share used, a bar is nearly out. Between 2 and 100, and above `warn_at`.
    pub critical_at: u8,
}

impl Default for UsageConfig {
    fn default() -> Self {
        Self {
            visible: true,
            providers: USAGE_PROVIDERS.to_vec(),
            show_names: true,
            display: UsageDisplay::default(),
            layout: UsageLayout::default(),
            warn_at: DEFAULT_USAGE_WARN_AT,
            critical_at: DEFAULT_USAGE_CRITICAL_AT,
        }
    }
}

/// Bots Lynx runs itself. Each provider is switched on here; its login is kept outside this file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BotsConfig {
    pub chatgpt: ChatGptBotsConfig,
    pub decider: DeciderBotsConfig,
    pub memory: MemoryBotsConfig,
}

/// Whether channels ask the Jev decision model who answers a message that names nobody. Off until the
/// user turns it on and saves a key, which is kept outside this file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DeciderBotsConfig {
    pub enabled: bool,
}

/// Whether a bot's conversations are read, now and then, for facts worth remembering. It costs one
/// short call to the bot's CLI per quiet conversation, so it can be turned off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MemoryBotsConfig {
    pub capture: bool,
}

impl Default for MemoryBotsConfig {
    fn default() -> Self {
        Self { capture: true }
    }
}

/// Whether bots may use the ChatGPT plan the user signed in with. Off until the user turns it on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatGptBotsConfig {
    pub enabled: bool,
}

/// Offers the local recorder in the app's footer. Off until the user enables it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PerformanceConfig {
    pub enabled: bool,
}

/// The effective settings: what `~/.lynx/config.json` says, with defaults for the rest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub layout: LayoutConfig,
    pub terminal: TerminalConfig,
    pub worktrees: WorktreesConfig,
    pub agents: AgentsConfig,
    pub git: GitConfig,
    pub orchestration: OrchestrationConfig,
    pub notifications: NotificationsConfig,
    pub browser: BrowserConfig,
    pub usage: UsageConfig,
    pub updates: UpdatesConfig,
    pub bots: BotsConfig,
    pub performance: PerformanceConfig,
}

/// One thing wrong with the config, addressed by its dotted key (`terminal.fontSize`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ConfigIssue {
    pub key: String,
    pub message: String,
}

impl ConfigIssue {
    fn new(key: &str, message: impl Into<String>) -> Self {
        Self {
            key: key.to_owned(),
            message: message.into(),
        }
    }
}

/// `~` and `~/rest` mean the home folder; anything else is taken as written.
pub fn expand_home(raw: &str, home: &Path) -> PathBuf {
    if raw == "~" {
        return home.to_owned();
    }
    match raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        Some(rest) => home.join(rest),
        None => PathBuf::from(raw),
    }
}

/// One setting of the file. Reading, checking and writing all go through this table, so a setting is
/// described once. Its default is the one in `Default`, never repeated here.
pub(super) struct Setting {
    /// Dotted path in the file. It is also the key an issue names.
    pub key: &'static str,
    pub kind: Kind,
}

/// What a value of a setting must look like. Null means unset, so it is never a problem.
pub(super) enum Kind {
    /// Text, trimmed; blank means unset. The rule says what else the text may hold.
    Text(Option<TextRule>),
    Flag,
    /// A whole number from `min` to `max`.
    Whole {
        min: u64,
        max: u64,
    },
    /// One of the names the type deserializes from, with the words an issue uses for it.
    Named(fn(&Value) -> bool, &'static str),
    /// Plans Lynx reads, without repeats.
    Plans,
    /// Sites: trimmed names, blank ones dropped.
    Sites,
    /// Launch arguments by agent name. Each entry is checked on its own; unknown names are not read.
    Arguments,
}

/// A rule on trimmed text: the problem with it, or `None` when it is fine.
type TextRule = fn(&str, &Path) -> Option<String>;

const USAGE_WARN_RANGE: (u64, u64) = (1, 99);
const USAGE_CRITICAL_RANGE: (u64, u64) = (2, 100);

const fn text(key: &'static str, rule: Option<TextRule>) -> Setting {
    Setting {
        key,
        kind: Kind::Text(rule),
    }
}

const fn flag(key: &'static str) -> Setting {
    Setting {
        key,
        kind: Kind::Flag,
    }
}

const fn whole(key: &'static str, range: (u64, u64)) -> Setting {
    Setting {
        key,
        kind: Kind::Whole {
            min: range.0,
            max: range.1,
        },
    }
}

const fn named<T: DeserializeOwned>(key: &'static str, expected: &'static str) -> Setting {
    Setting {
        key,
        kind: Kind::Named(is_named::<T>, expected),
    }
}

fn is_named<T: DeserializeOwned>(value: &Value) -> bool {
    T::deserialize(value).is_ok()
}

/// Every setting in the order the file is read. An issue for a bad value names its key.
pub(super) const SETTINGS: &[Setting] = &[
    text("terminal.fontFamily", Some(font_family_rule)),
    text("terminal.shell", Some(shell_rule)),
    whole(
        "terminal.fontSize",
        (MIN_FONT_SIZE as u64, MAX_FONT_SIZE as u64),
    ),
    whole("terminal.scrollback", (0, MAX_SCROLLBACK as u64)),
    flag("terminal.copyOnSelect"),
    flag("terminal.ptyDaemon"),
    named::<BellStyle>("terminal.bell", "must be none or visual"),
    flag("terminal.macOptionIsMeta"),
    flag("terminal.closeOnExit"),
    flag("terminal.confirmClose"),
    named::<ColorScheme>("terminal.colorScheme", COLOUR_SCHEME_WORDS),
    named::<ColorScheme>("terminal.textColorScheme", COLOUR_SCHEME_WORDS),
    text("worktrees.directory", Some(directory_rule)),
    named::<LaunchMode>("agents.launchMode", "must be manual or yolo"),
    Setting {
        key: "agents.launchArguments",
        kind: Kind::Arguments,
    },
    named::<LayoutMode>("layout.mode", "must be canvas or chat"),
    flag("notifications.onDone"),
    flag("notifications.onNeedsYou"),
    flag("notifications.onUpdate"),
    flag("updates.checkAutomatically"),
    flag("bots.chatgpt.enabled"),
    flag("bots.decider.enabled"),
    flag("bots.memory.capture"),
    flag("performance.enabled"),
    named::<AgentBrowserAccess>("browser.agentAccess", "must be off, readOnly or full"),
    Setting {
        key: "browser.allowedSites",
        kind: Kind::Sites,
    },
    flag("browser.agentEvaluate"),
    flag("browser.agentUpload"),
    flag("browser.agentDownload"),
    flag("usage.visible"),
    Setting {
        key: "usage.providers",
        kind: Kind::Plans,
    },
    flag("usage.showNames"),
    named::<UsageDisplay>("usage.display", "must be used or remaining"),
    named::<UsageLayout>("usage.layout", "must be compact or detailed"),
    whole("usage.warnAt", USAGE_WARN_RANGE),
    whole("usage.criticalAt", USAGE_CRITICAL_RANGE),
    named::<CommitMessageAgent>(
        "git.commitMessageAgent",
        "must be auto, claude, codex or opencode",
    ),
    named::<CommitMessageStyle>(
        "git.commitMessageStyle",
        "must be conventional, plain or custom",
    ),
    text("git.commitMessageInstructions", Some(instructions_rule)),
    flag("orchestration.enabled"),
    flag("orchestration.releaseFinishedWorkers"),
];

const COLOUR_SCHEME_WORDS: &str = "must be one of the colour schemes the settings offer";

fn font_family_rule(text: &str, _: &Path) -> Option<String> {
    text.chars()
        .any(|c| c.is_control() || matches!(c, ';' | '{' | '}'))
        .then(|| "use a comma-separated list of font names, like in CSS".to_owned())
}

fn shell_rule(text: &str, _: &Path) -> Option<String> {
    text.chars()
        .any(char::is_control)
        .then(|| "must be a single program path or name".to_owned())
}

fn directory_rule(text: &str, home: &Path) -> Option<String> {
    (!expand_home(text, home).is_absolute())
        .then(|| "must be an absolute path, or start with ~".to_owned())
}

fn instructions_rule(text: &str, _: &Path) -> Option<String> {
    if text.chars().any(|c| c.is_control() && c != '\n') {
        Some("must be plain text; line breaks are allowed".to_owned())
    } else if text.chars().count() > MAX_COMMIT_INSTRUCTIONS_CHARS {
        Some(format!(
            "must be at most {MAX_COMMIT_INSTRUCTIONS_CHARS} characters"
        ))
    } else {
        None
    }
}

/// One agent's launch arguments: one line, and not too long.
fn argument_problem(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(text) => {
            let text = text.trim();
            if text.chars().any(char::is_control) {
                Some("must be one line of arguments".to_owned())
            } else if text.chars().count() > MAX_LAUNCH_ARGUMENTS_CHARS {
                Some(format!(
                    "must be at most {MAX_LAUNCH_ARGUMENTS_CHARS} characters"
                ))
            } else {
                None
            }
        }
        _ => Some("must be text".to_owned()),
    }
}

/// Puts a value in the form it is stored and compared in: text trimmed, blank text unset, site and
/// plan lists tidied. Anything else is left as it is for `problem` to judge.
fn tidy(setting: &Setting, value: Value) -> Value {
    match (&setting.kind, value) {
        (Kind::Text(_), Value::String(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Value::Null
            } else {
                Value::String(trimmed.to_owned())
            }
        }
        (Kind::Sites, Value::Array(items)) => Value::Array(
            items
                .into_iter()
                .filter_map(|item| match item {
                    Value::String(site) => {
                        let trimmed = site.trim();
                        (!trimmed.is_empty()).then(|| Value::String(trimmed.to_owned()))
                    }
                    other => Some(other),
                })
                .collect(),
        ),
        (Kind::Plans, Value::Array(items)) => {
            let mut unique: Vec<Value> = Vec::new();
            for item in items {
                if !unique.contains(&item) {
                    unique.push(item);
                }
            }
            Value::Array(unique)
        }
        (_, value) => value,
    }
}

/// The problem with a tidied value of a setting, or `None` when it is fine. Null is always fine.
fn problem(kind: &Kind, value: &Value, home: &Path) -> Option<String> {
    if value.is_null() {
        return None;
    }
    match kind {
        Kind::Text(rule) => match value.as_str() {
            Some(text) => rule.and_then(|rule| rule(text, home)),
            None => Some("must be text".to_owned()),
        },
        Kind::Flag => (!value.is_boolean()).then(|| "must be true or false".to_owned()),
        Kind::Whole { min, max } => {
            let in_range = value.as_u64().is_some_and(|n| (*min..=*max).contains(&n));
            (!in_range).then(|| format!("must be a whole number between {min} and {max}"))
        }
        Kind::Named(valid, words) => (!valid(value)).then(|| (*words).to_owned()),
        Kind::Plans => {
            let plans_ok = value.as_array().is_some_and(|items| {
                items.iter().all(|item| {
                    HarnessId::deserialize(item).is_ok_and(|id| USAGE_PROVIDERS.contains(&id))
                })
            });
            (!plans_ok).then(|| "must list plan names such as claude and codex".to_owned())
        }
        Kind::Sites => sites_problem(value),
        // Checked entry by entry, see `read_arguments` and `check_config`.
        Kind::Arguments => None,
    }
}

fn sites_problem(value: &Value) -> Option<String> {
    let Some(items) = value.as_array() else {
        return Some("must be a list of site names".to_owned());
    };
    if items.iter().any(|item| !item.is_string()) {
        return Some("must be a list of site names".to_owned());
    }
    if items.len() > MAX_ALLOWED_SITES {
        return Some(format!("must list at most {MAX_ALLOWED_SITES} sites"));
    }
    items
        .iter()
        .filter_map(Value::as_str)
        .find(|site| !looks_like_site(site))
        .map(|site| format!("{site} is not a site name; use names like example.com"))
}

/// Usage levels must not contradict each other. Each one is checked alone first, so this only
/// speaks when both are in range.
fn levels_issue(json: &Value) -> Option<ConfigIssue> {
    let warn = json.pointer("/usage/warnAt")?.as_u64()?;
    let critical = json.pointer("/usage/criticalAt")?.as_u64()?;
    let both_in_range = (USAGE_WARN_RANGE.0..=USAGE_WARN_RANGE.1).contains(&warn)
        && (USAGE_CRITICAL_RANGE.0..=USAGE_CRITICAL_RANGE.1).contains(&critical);
    (both_in_range && warn >= critical).then(|| {
        ConfigIssue::new(
            "usage.thresholds",
            "getting close must be lower than almost used up",
        )
    })
}

/// `/terminal/fontSize` for `terminal.fontSize`.
pub(super) fn pointer(key: &str) -> String {
    format!("/{}", key.replace('.', "/"))
}

fn set_at(json: &mut Value, key: &str, value: Value) {
    if let Some(slot) = json.pointer_mut(&pointer(key)) {
        *slot = value;
    }
}

/// The raw value at a setting's path, or `None` when it is absent or null. A section on the way
/// that is not an object is reported once, under its own name.
fn raw_at<'a>(
    root: &'a Map<String, Value>,
    key: &str,
    reported: &mut HashSet<String>,
    issues: &mut Vec<ConfigIssue>,
) -> Option<&'a Value> {
    let mut object = root;
    let mut parts = key.split('.').peekable();
    let mut section = String::new();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return match object.get(part) {
                None | Some(Value::Null) => None,
                Some(value) => Some(value),
            };
        }
        if !section.is_empty() {
            section.push('.');
        }
        section.push_str(part);
        match object.get(part) {
            None => return None,
            Some(Value::Object(map)) => object = map,
            Some(_) => {
                if reported.insert(section.clone()) {
                    issues.push(ConfigIssue::new(&section, "must be an object"));
                }
                return None;
            }
        }
    }
    None
}

/// Reads each agent's arguments into `config`. Names Lynx does not know are skipped; an entry with a
/// problem is reported and left at its default.
fn read_arguments(raw: &Value, key: &str, config: &mut Value, issues: &mut Vec<ConfigIssue>) {
    let Value::Object(by_agent) = raw else {
        issues.push(ConfigIssue::new(
            key,
            "must be an object, with an agent name for each entry",
        ));
        return;
    };
    let Some(arguments) = config
        .pointer_mut(&pointer(key))
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    for (name, value) in by_agent {
        let Some(harness) = harness_named(name) else {
            continue;
        };
        if let Some(message) = argument_problem(value) {
            issues.push(ConfigIssue::new(&format!("{key}.{name}"), message));
        } else if let Value::String(text) = value {
            arguments.insert(harness_name(harness).to_owned(), json!(text.trim()));
        }
    }
}

/// Checks a whole config as JSON, tidying it in place. The issues are for a save to refuse.
fn check_config(json: &mut Value, home: &Path) -> Vec<ConfigIssue> {
    let mut issues = Vec::new();
    for setting in SETTINGS {
        if let Kind::Arguments = setting.kind {
            continue;
        }
        let Some(slot) = json.pointer_mut(&pointer(setting.key)) else {
            continue;
        };
        let value = tidy(setting, slot.take());
        if let Some(message) = problem(&setting.kind, &value, home) {
            issues.push(ConfigIssue::new(setting.key, message));
        }
        *slot = value;
    }
    if let Some(Value::Object(by_agent)) = json.pointer_mut("/agents/launchArguments") {
        for (name, value) in by_agent.iter_mut() {
            if let Value::String(text) = value {
                *text = text.trim().to_owned();
            }
            if let Some(message) = argument_problem(value) {
                issues.push(ConfigIssue::new(
                    &format!("agents.launchArguments.{name}"),
                    message,
                ));
            }
        }
    }
    issues
}

/// The defaults as JSON, with the names the file uses.
pub fn default_json() -> Result<Value, serde_json::Error> {
    serde_json::to_value(AppConfig::default())
}

impl AppConfig {
    /// The config as the file stores it (tidied), and what is wrong with it. A save is refused when
    /// the issues are not empty.
    pub fn prepare(&self, home: &Path) -> Result<(Value, Vec<ConfigIssue>), serde_json::Error> {
        let mut json = serde_json::to_value(self)?;
        let mut issues = check_config(&mut json, home);
        issues.extend(levels_issue(&json));
        Ok((json, issues))
    }
}

/// Reads the config leniently: a bad field is reported and replaced by its default
/// instead of failing the whole file. Unknown keys are ignored here (and kept on write).
pub fn parse_config(value: &Value, home: &Path) -> (AppConfig, Vec<ConfigIssue>) {
    let Some(root) = value.as_object() else {
        return (
            AppConfig::default(),
            vec![ConfigIssue::new("", "the top level must be a JSON object")],
        );
    };
    let mut issues = Vec::new();
    let Ok(mut json) = default_json() else {
        issues.push(ConfigIssue::new("", "could not read the defaults"));
        return (AppConfig::default(), issues);
    };
    let mut reported = HashSet::new();
    for setting in SETTINGS {
        let Some(raw) = raw_at(root, setting.key, &mut reported, &mut issues) else {
            continue;
        };
        if let Kind::Arguments = setting.kind {
            read_arguments(raw, setting.key, &mut json, &mut issues);
            continue;
        }
        let value = tidy(setting, raw.clone());
        match problem(&setting.kind, &value, home) {
            Some(message) => issues.push(ConfigIssue::new(setting.key, message)),
            None if !value.is_null() => set_at(&mut json, setting.key, value),
            None => {}
        }
    }
    if let Some(issue) = levels_issue(&json) {
        set_at(&mut json, "usage.warnAt", json!(DEFAULT_USAGE_WARN_AT));
        set_at(
            &mut json,
            "usage.criticalAt",
            json!(DEFAULT_USAGE_CRITICAL_AT),
        );
        issues.push(issue);
    }
    match serde_json::from_value(json) {
        Ok(config) => (config, issues),
        Err(error) => {
            issues.push(ConfigIssue::new(
                "",
                format!("could not read the config: {error}"),
            ));
            (AppConfig::default(), issues)
        }
    }
}

/// A host name such as `example.com`, with an optional `*.` in front.
fn looks_like_site(site: &str) -> bool {
    let name = site.strip_prefix("*.").unwrap_or(site);
    !name.is_empty()
        && name.chars().count() <= MAX_SITE_CHARS
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        && !name.starts_with(['.', '-'])
        && !name.ends_with(['.', '-'])
}

/// Nests a value under its dotted key, the way the file holds it.
#[cfg(test)]
pub(crate) fn file_with(key: &str, value: Value) -> Value {
    key.split('.')
        .rev()
        .fold(value, |inner, part| json!({ part: inner }))
}

/// A valid, non-default value and an invalid one for every setting, as JSON. The tests read each
/// setting through them, so a setting added to `SETTINGS` needs its line here.
#[cfg(test)]
pub(crate) const EXAMPLES: &[(&str, &str, &str)] = &[
    ("terminal.fontFamily", r#""Fira Code""#, r#""Fira;Code""#),
    ("terminal.shell", r#""/bin/fish""#, r#""/bin/\u0007fish""#),
    ("terminal.fontSize", "16", "99"),
    ("terminal.scrollback", "1000", "999999999"),
    ("terminal.copyOnSelect", "true", "1"),
    ("terminal.ptyDaemon", "true", r#""yes""#),
    ("terminal.bell", r#""none""#, r#""sound""#),
    ("terminal.macOptionIsMeta", "true", "0"),
    ("terminal.closeOnExit", "true", r#""yes""#),
    ("terminal.confirmClose", "true", "[]"),
    ("terminal.colorScheme", r#""nord""#, r#""neon""#),
    ("terminal.textColorScheme", r#""dracula""#, r#""red""#),
    ("worktrees.directory", r#""~/trees""#, r#""relative/path""#),
    ("agents.launchMode", r#""manual""#, r#""fast""#),
    (
        "agents.launchArguments",
        r#"{"claude":"--model opus"}"#,
        r#"{"claude":7}"#,
    ),
    ("layout.mode", r#""chat""#, r#""grid""#),
    ("notifications.onDone", "false", r#""no""#),
    ("notifications.onNeedsYou", "false", "2"),
    ("notifications.onUpdate", "false", r#""no""#),
    ("updates.checkAutomatically", "false", r#""no""#),
    ("bots.chatgpt.enabled", "true", r#""yes""#),
    ("bots.decider.enabled", "true", "1"),
    ("bots.memory.capture", "false", "1"),
    ("performance.enabled", "true", r#""yes""#),
    ("browser.agentAccess", r#""readOnly""#, r#""sometimes""#),
    (
        "browser.allowedSites",
        r#"["example.com"]"#,
        r#""example.com""#,
    ),
    ("browser.agentEvaluate", "true", r#""no""#),
    ("browser.agentUpload", "true", "1"),
    ("browser.agentDownload", "true", r#""yes""#),
    ("usage.visible", "false", r#""no""#),
    ("usage.providers", r#"["codex"]"#, r#"["cursor"]"#),
    ("usage.showNames", "false", "1"),
    ("usage.display", r#""remaining""#, r#""half""#),
    ("usage.layout", r#""detailed""#, r#""huge""#),
    ("usage.warnAt", "60", "150"),
    ("usage.criticalAt", "85", "1"),
    ("git.commitMessageAgent", r#""codex""#, r#""gemini""#),
    ("git.commitMessageStyle", r#""custom""#, r#""emoji""#),
    (
        "git.commitMessageInstructions",
        r#""Write in Portuguese.""#,
        r#""bell\u0007here""#,
    ),
    ("orchestration.enabled", "true", r#""yes""#),
    ("orchestration.releaseFinishedWorkers", "true", "2"),
];

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    // Absolute on the platform the tests run on, so `~` expands to a real directory.
    const HOME: &str = if cfg!(windows) {
        r"C:\home\dev"
    } else {
        "/home/dev"
    };

    fn parse(value: Value) -> (AppConfig, Vec<ConfigIssue>) {
        parse_config(&value, Path::new(HOME))
    }

    fn keys(issues: &[ConfigIssue]) -> Vec<&str> {
        issues.iter().map(|issue| issue.key.as_str()).collect()
    }

    fn validate(config: &AppConfig) -> Vec<ConfigIssue> {
        match config.prepare(Path::new(HOME)) {
            Ok((_, issues)) => issues,
            Err(error) => vec![ConfigIssue::new("", error.to_string())],
        }
    }

    fn example(text: &str) -> Value {
        serde_json::from_str(text).expect("example")
    }

    fn field(config: &AppConfig, key: &str) -> Option<Value> {
        serde_json::to_value(config)
            .expect("json")
            .pointer(&pointer(key))
            .cloned()
    }

    #[test]
    fn an_empty_object_means_all_defaults_and_no_complaints() {
        let (config, issues) = parse(json!({}));
        assert_eq!(config, AppConfig::default());
        assert!(issues.is_empty());
    }

    #[test]
    fn performance_capture_defaults_to_off_and_requires_a_boolean_opt_in() {
        assert!(!parse(json!({})).0.performance.enabled);
        let (enabled, issues) = parse(json!({ "performance": { "enabled": true } }));
        assert!(enabled.performance.enabled && issues.is_empty());
        let (invalid, issues) = parse(json!({ "performance": { "enabled": "true" } }));
        assert!(!invalid.performance.enabled);
        assert_eq!(keys(&issues), ["performance.enabled"]);
    }

    #[test]
    fn reads_every_known_field() {
        let (config, issues) = parse(json!({
            "terminal": { "fontFamily": "Fira Code", "fontSize": 16, "shell": "/usr/bin/fish", "scrollback": 20000 },
            "worktrees": { "directory": "~/trees" }
        }));
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(config.terminal.font_family.as_deref(), Some("Fira Code"));
        assert_eq!(config.terminal.font_size, 16);
        assert_eq!(config.terminal.shell.as_deref(), Some("/usr/bin/fish"));
        assert_eq!(config.terminal.scrollback, 20000);
        assert_eq!(config.worktrees.directory.as_deref(), Some("~/trees"));
    }

    #[test]
    fn unknown_keys_are_ignored_without_complaint() {
        let (config, issues) =
            parse(json!({ "futureThing": 1, "terminal": { "newOption": true } }));
        assert_eq!(config, AppConfig::default());
        assert!(issues.is_empty());
    }

    #[test]
    fn a_bad_field_is_reported_and_defaulted_while_the_rest_still_applies() {
        let (config, issues) = parse(json!({
            "terminal": { "fontSize": 99, "scrollback": 1000, "shell": "/bin/zsh" }
        }));
        assert_eq!(keys(&issues), ["terminal.fontSize"]);
        assert_eq!(config.terminal.font_size, DEFAULT_FONT_SIZE);
        assert_eq!(config.terminal.scrollback, 1000);
        assert_eq!(config.terminal.shell.as_deref(), Some("/bin/zsh"));
    }

    #[test]
    fn wrong_types_are_reported_per_field() {
        let (config, issues) = parse(json!({
            "terminal": { "fontSize": "big", "shell": 5, "scrollback": -1, "fontFamily": ["a"] },
            "worktrees": { "directory": 7 }
        }));
        assert_eq!(
            keys(&issues),
            [
                "terminal.fontFamily",
                "terminal.shell",
                "terminal.fontSize",
                "terminal.scrollback",
                "worktrees.directory"
            ]
        );
        assert_eq!(config, AppConfig::default());
    }

    #[test]
    fn a_section_that_is_not_an_object_is_reported() {
        let (config, issues) = parse(json!({ "terminal": 3, "worktrees": [] }));
        assert_eq!(keys(&issues), ["terminal", "worktrees"]);
        assert_eq!(config, AppConfig::default());
    }

    #[test]
    fn a_top_level_that_is_not_an_object_is_reported() {
        let (config, issues) = parse(json!([1, 2]));
        assert_eq!(keys(&issues), [""]);
        assert_eq!(config, AppConfig::default());
    }

    #[test]
    fn several_invalid_values_are_all_reset_and_reported() {
        let (config, issues) = parse(json!({
            "terminal": { "fontSize": 1, "scrollback": 999999999 },
            "worktrees": { "directory": "relative/path" }
        }));
        assert_eq!(
            keys(&issues),
            [
                "terminal.fontSize",
                "terminal.scrollback",
                "worktrees.directory"
            ]
        );
        assert_eq!(config, AppConfig::default());
    }

    #[test]
    fn blank_text_means_unset() {
        let (config, issues) = parse(json!({ "terminal": { "shell": "   ", "fontFamily": "" } }));
        assert!(issues.is_empty());
        assert_eq!(config.terminal.shell, None);
        assert_eq!(config.terminal.font_family, None);
    }

    #[test]
    fn font_lists_cannot_smuggle_css() {
        let config = AppConfig {
            terminal: TerminalConfig {
                font_family: Some("Fira Code; color: red".to_owned()),
                ..TerminalConfig::default()
            },
            ..AppConfig::default()
        };
        assert_eq!(keys(&validate(&config)), ["terminal.fontFamily"]);
    }

    #[test]
    fn directories_accept_absolute_paths_and_a_home_prefix() {
        let absolute = if cfg!(windows) {
            r"C:\srv\trees"
        } else {
            "/srv/trees"
        };
        for ok in [absolute, "~", "~/trees"] {
            let config = AppConfig {
                worktrees: WorktreesConfig {
                    directory: Some(ok.to_owned()),
                },
                ..AppConfig::default()
            };
            assert!(validate(&config).is_empty(), "{ok}");
        }
    }

    #[test]
    fn expands_the_home_prefix_only_at_the_start() {
        let home = Path::new(HOME);
        assert_eq!(expand_home("~", home), PathBuf::from(HOME));
        assert_eq!(
            expand_home("~/trees", home),
            PathBuf::from(HOME).join("trees")
        );
        assert_eq!(expand_home("/a/~/b", home), PathBuf::from("/a/~/b"));
        assert_eq!(expand_home("~user/x", home), PathBuf::from("~user/x"));
    }

    #[test]
    fn reads_the_terminal_behaviour_options() {
        let (config, issues) = parse(json!({
            "terminal": {
                "copyOnSelect": true,
                "bell": "none",
                "macOptionIsMeta": true,
                "closeOnExit": true,
                "confirmClose": true
            }
        }));
        assert!(issues.is_empty(), "{issues:?}");
        assert!(config.terminal.copy_on_select);
        assert_eq!(config.terminal.bell, BellStyle::None);
        assert!(config.terminal.mac_option_is_meta);
        assert!(config.terminal.close_on_exit);
        assert!(config.terminal.confirm_close);
    }

    #[test]
    fn behaviour_options_default_to_quiet_with_a_visual_bell() {
        let terminal = TerminalConfig::default();
        assert!(!terminal.copy_on_select);
        assert_eq!(terminal.bell, BellStyle::Visual);
        assert!(!terminal.mac_option_is_meta);
        assert!(!terminal.close_on_exit);
        assert!(!terminal.confirm_close);
    }

    #[test]
    fn a_bell_outside_the_list_and_non_boolean_flags_fall_back_to_defaults() {
        let (config, issues) = parse(json!({
            "terminal": { "bell": "sound", "copyOnSelect": "yes", "confirmClose": 0 }
        }));
        assert_eq!(
            keys(&issues),
            [
                "terminal.copyOnSelect",
                "terminal.bell",
                "terminal.confirmClose"
            ]
        );
        assert_eq!(config.terminal, TerminalConfig::default());
    }

    #[test]
    fn reads_the_theme_and_the_text_theme() {
        let (config, issues) = parse(json!({
            "terminal": { "colorScheme": "solarizedDark", "textColorScheme": "dracula" }
        }));
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(config.terminal.color_scheme, ColorScheme::SolarizedDark);
        assert_eq!(
            config.terminal.text_color_scheme,
            Some(ColorScheme::Dracula)
        );
    }

    #[test]
    fn unknown_themes_fall_back_to_defaults() {
        let (config, issues) = parse(json!({
            "terminal": { "colorScheme": "neon", "textColorScheme": "red" }
        }));
        assert_eq!(
            keys(&issues),
            ["terminal.colorScheme", "terminal.textColorScheme"]
        );
        assert_eq!(config.terminal, TerminalConfig::default());
    }

    #[test]
    fn reads_the_arguments_of_each_agent_by_its_name() {
        let (config, issues) = parse(json!({
            "agents": { "launchArguments": { "claude": "  --model opus  " } }
        }));
        assert!(issues.is_empty());
        assert_eq!(
            config.agents.launch_arguments,
            BTreeMap::from([(HarnessId::Claude, "--model opus".to_owned())])
        );
    }

    #[test]
    fn an_empty_argument_text_means_on_with_no_arguments_of_its_own() {
        let (config, issues) = parse(json!({
            "agents": { "launchArguments": { "codex": "   " } }
        }));
        assert!(issues.is_empty());
        assert_eq!(
            config.agents.launch_arguments,
            BTreeMap::from([(HarnessId::Codex, String::new())])
        );
    }

    #[test]
    fn reads_the_launch_mode_and_yolo_is_the_default() {
        assert_eq!(parse(json!({})).0.agents.launch_mode, LaunchMode::Yolo);
        let (config, issues) = parse(json!({ "agents": { "launchMode": "manual" } }));
        assert!(issues.is_empty());
        assert_eq!(config.agents.launch_mode, LaunchMode::Manual);
    }

    #[test]
    fn an_unknown_launch_mode_is_reported_and_the_default_is_used() {
        let (config, issues) = parse(json!({ "agents": { "launchMode": "fast" } }));
        assert_eq!(keys(&issues), ["agents.launchMode"]);
        assert_eq!(config.agents.launch_mode, LaunchMode::Yolo);
    }

    #[test]
    fn unknown_agent_names_are_ignored_without_complaint() {
        let (config, issues) = parse(json!({
            "agents": { "launchArguments": { "mystery": "--x" } }
        }));
        assert!(issues.is_empty());
        assert!(config.agents.launch_arguments.is_empty());
    }

    #[test]
    fn arguments_must_be_text_on_one_line_and_not_too_long() {
        let (config, issues) = parse(json!({
            "agents": { "launchArguments": { "claude": 7, "codex": "--a\n--b" } }
        }));
        assert_eq!(
            keys(&issues),
            [
                "agents.launchArguments.claude",
                "agents.launchArguments.codex"
            ]
        );
        assert!(config.agents.launch_arguments.is_empty());

        let long = "x".repeat(MAX_LAUNCH_ARGUMENTS_CHARS + 1);
        let (_, issues) = parse(json!({
            "agents": { "launchArguments": { "claude": long } }
        }));
        assert_eq!(keys(&issues), ["agents.launchArguments.claude"]);
    }

    #[test]
    fn a_list_of_arguments_that_is_not_an_object_is_reported() {
        let (_, issues) = parse(json!({ "agents": { "launchArguments": ["--x"] } }));
        assert_eq!(keys(&issues), ["agents.launchArguments"]);
    }

    #[test]
    fn git_settings_default_to_automatic_agent_and_conventional_style() {
        let (config, issues) = parse(json!({}));

        assert!(issues.is_empty());
        assert_eq!(config.git.commit_message_agent, CommitMessageAgent::Auto);
        assert_eq!(
            config.git.commit_message_style,
            CommitMessageStyle::Conventional
        );
        assert_eq!(config.git.commit_message_instructions, None);
    }

    #[test]
    fn opencode_is_a_commit_message_agent_and_the_error_lists_all_of_them() {
        let (config, issues) = parse(json!({ "git": { "commitMessageAgent": "opencode" } }));
        assert!(issues.is_empty());
        assert_eq!(
            config.git.commit_message_agent,
            CommitMessageAgent::Opencode
        );

        let (_, issues) = parse(json!({ "git": { "commitMessageAgent": "gemini" } }));
        assert_eq!(keys(&issues), ["git.commitMessageAgent"]);
        assert!(issues[0].message.contains("opencode"));
    }

    #[test]
    fn reads_the_commit_message_agent_style_and_instructions() {
        let (config, issues) = parse(json!({
            "git": {
                "commitMessageAgent": "codex",
                "commitMessageStyle": "custom",
                "commitMessageInstructions": "Write in Portuguese."
            }
        }));

        assert!(issues.is_empty());
        assert_eq!(config.git.commit_message_agent, CommitMessageAgent::Codex);
        assert_eq!(config.git.commit_message_style, CommitMessageStyle::Custom);
        assert_eq!(
            config.git.commit_message_instructions.as_deref(),
            Some("Write in Portuguese.")
        );
    }

    #[test]
    fn an_unknown_agent_or_style_is_reported_and_defaulted() {
        let (config, issues) = parse(json!({
            "git": { "commitMessageAgent": "gemini", "commitMessageStyle": "emoji" }
        }));

        assert_eq!(
            keys(&issues),
            ["git.commitMessageAgent", "git.commitMessageStyle"]
        );
        assert_eq!(config.git.commit_message_agent, CommitMessageAgent::Auto);
        assert_eq!(
            config.git.commit_message_style,
            CommitMessageStyle::Conventional
        );
    }

    #[test]
    fn blank_instructions_mean_none_and_line_breaks_are_kept() {
        let (config, _) = parse(json!({ "git": { "commitMessageInstructions": "   " } }));
        assert_eq!(config.git.commit_message_instructions, None);

        let (config, issues) = parse(json!({
            "git": { "commitMessageInstructions": "First line.\nSecond line." }
        }));
        assert!(issues.is_empty());
        assert_eq!(
            config.git.commit_message_instructions.as_deref(),
            Some("First line.\nSecond line.")
        );
    }

    #[test]
    fn instructions_with_other_control_characters_or_too_long_are_reset() {
        let (config, issues) = parse(json!({
            "git": { "commitMessageInstructions": "bell\u{7}here" }
        }));
        assert_eq!(keys(&issues), ["git.commitMessageInstructions"]);
        assert_eq!(config.git.commit_message_instructions, None);

        let long = "x".repeat(MAX_COMMIT_INSTRUCTIONS_CHARS + 1);
        let (config, issues) = parse(json!({ "git": { "commitMessageInstructions": long } }));
        assert_eq!(keys(&issues), ["git.commitMessageInstructions"]);
        assert_eq!(config.git.commit_message_instructions, None);
    }

    #[test]
    fn notifications_default_to_on_and_read_each_flag() {
        let (config, issues) = parse(json!({}));
        assert!(issues.is_empty());
        assert!(config.notifications.on_done && config.notifications.on_needs_you);

        let (config, issues) = parse(json!({ "notifications": { "onDone": false } }));
        assert!(issues.is_empty());
        assert!(!config.notifications.on_done);
        assert!(config.notifications.on_needs_you);
    }

    #[test]
    fn an_invalid_notification_flag_is_reported_and_keeps_the_default() {
        let (config, issues) = parse(json!({ "notifications": { "onNeedsYou": "yes" } }));
        assert_eq!(keys(&issues), ["notifications.onNeedsYou"]);
        assert!(config.notifications.on_needs_you);
    }

    #[test]
    fn update_notifications_and_automatic_checks_default_to_on() {
        let (config, issues) = parse(json!({}));
        assert!(issues.is_empty());
        assert!(config.notifications.on_update);
        assert!(config.updates.check_automatically);

        let (config, issues) = parse(json!({
            "notifications": { "onUpdate": false },
            "updates": { "checkAutomatically": false },
        }));
        assert!(issues.is_empty());
        assert!(!config.notifications.on_update);
        assert!(!config.updates.check_automatically);
    }

    #[test]
    fn an_invalid_update_flag_is_reported_and_keeps_the_default() {
        let (config, issues) = parse(json!({ "updates": { "checkAutomatically": "no" } }));
        assert_eq!(keys(&issues), ["updates.checkAutomatically"]);
        assert!(config.updates.check_automatically);
    }

    #[test]
    fn bots_stay_off_until_the_user_turns_them_on() {
        let (config, issues) = parse(json!({}));
        assert!(issues.is_empty());
        assert!(!config.bots.chatgpt.enabled);

        let (config, issues) = parse(json!({ "bots": { "chatgpt": { "enabled": true } } }));
        assert!(issues.is_empty());
        assert!(config.bots.chatgpt.enabled);
    }

    #[test]
    fn memory_capture_is_on_by_default_and_a_bad_value_keeps_it() {
        assert!(parse(json!({})).0.bots.memory.capture);
        let (config, _) = parse(json!({ "bots": { "memory": { "capture": false } } }));
        assert!(!config.bots.memory.capture);

        let (config, issues) = parse(json!({ "bots": { "memory": { "capture": 1 } } }));
        assert_eq!(keys(&issues), ["bots.memory.capture"]);
        assert!(config.bots.memory.capture);
    }

    #[test]
    fn the_decider_switch_is_read_and_a_bad_one_keeps_the_default() {
        let (config, issues) = parse(json!({ "bots": { "decider": { "enabled": true } } }));
        assert!(issues.is_empty());
        assert!(config.bots.decider.enabled);

        let (config, issues) = parse(json!({ "bots": { "decider": { "enabled": 1 } } }));
        assert_eq!(keys(&issues), ["bots.decider.enabled"]);
        assert!(!config.bots.decider.enabled);
    }

    #[test]
    fn an_invalid_bots_flag_is_reported_and_keeps_the_default() {
        let (config, issues) = parse(json!({ "bots": { "chatgpt": { "enabled": "yes" } } }));
        assert_eq!(keys(&issues), ["bots.chatgpt.enabled"]);
        assert!(!config.bots.chatgpt.enabled);
    }

    #[test]
    fn the_browser_defaults_to_full_access_on_any_site() {
        let (config, issues) = parse(json!({}));
        assert!(issues.is_empty());
        assert_eq!(config.browser.agent_access, AgentBrowserAccess::Full);
        assert!(config.browser.allowed_sites.is_empty());
    }

    #[test]
    fn the_browser_settings_are_read_and_sites_are_trimmed() {
        let (config, issues) = parse(json!({
            "browser": { "agentAccess": "readOnly", "allowedSites": [" example.com ", "", "*.docs.rs"] }
        }));
        assert!(issues.is_empty());
        assert_eq!(config.browser.agent_access, AgentBrowserAccess::ReadOnly);
        assert_eq!(config.browser.allowed_sites, ["example.com", "*.docs.rs"]);
    }

    #[test]
    fn a_bad_browser_access_is_reported_and_keeps_the_default() {
        let (config, issues) = parse(json!({ "browser": { "agentAccess": "sometimes" } }));
        assert_eq!(keys(&issues), ["browser.agentAccess"]);
        assert_eq!(config.browser.agent_access, AgentBrowserAccess::Full);
    }

    #[test]
    fn a_site_list_that_is_not_names_is_reported_and_dropped() {
        let (config, issues) =
            parse(json!({ "browser": { "allowedSites": ["https://example.com/x"] } }));
        assert_eq!(keys(&issues), ["browser.allowedSites"]);
        assert!(config.browser.allowed_sites.is_empty());

        let (_, issues) = parse(json!({ "browser": { "allowedSites": "example.com" } }));
        assert_eq!(keys(&issues), ["browser.allowedSites"]);
    }

    #[test]
    fn usage_defaults_show_both_plans_compact_and_used() {
        let (config, issues) = parse(json!({}));

        assert!(issues.is_empty());
        assert!(config.usage.visible);
        assert_eq!(config.usage.providers, USAGE_PROVIDERS.to_vec());
        assert!(config.usage.show_names);
        assert_eq!(config.usage.display, UsageDisplay::Used);
        assert_eq!(config.usage.layout, UsageLayout::Compact);
        assert_eq!((config.usage.warn_at, config.usage.critical_at), (75, 90));
    }

    #[test]
    fn usage_values_are_read_from_the_file() {
        let (config, issues) = parse(json!({ "usage": {
            "visible": false,
            "providers": ["codex"],
            "showNames": false,
            "display": "remaining",
            "layout": "detailed",
            "warnAt": 60,
            "criticalAt": 85
        } }));

        assert!(issues.is_empty(), "{issues:?}");
        assert!(!config.usage.visible);
        assert_eq!(config.usage.providers, vec![HarnessId::Codex]);
        assert!(!config.usage.show_names);
        assert_eq!(config.usage.display, UsageDisplay::Remaining);
        assert_eq!(config.usage.layout, UsageLayout::Detailed);
        assert_eq!((config.usage.warn_at, config.usage.critical_at), (60, 85));
    }

    #[test]
    fn a_plan_lynx_cannot_read_is_reported_and_the_list_goes_back_to_default() {
        let (config, issues) = parse(json!({ "usage": { "providers": ["cursor"] } }));

        assert_eq!(keys(&issues), ["usage.providers"]);
        assert_eq!(config.usage.providers, USAGE_PROVIDERS.to_vec());
    }

    #[test]
    fn a_repeated_plan_is_listed_once() {
        let (config, issues) =
            parse(json!({ "usage": { "providers": ["codex", "claude", "codex"] } }));

        assert!(issues.is_empty());
        assert_eq!(
            config.usage.providers,
            vec![HarnessId::Codex, HarnessId::Claude]
        );
    }

    #[test]
    fn an_unknown_display_or_layout_falls_back_to_its_default() {
        let (config, issues) = parse(json!({ "usage": { "display": "half", "layout": "huge" } }));

        assert_eq!(keys(&issues), ["usage.display", "usage.layout"]);
        assert_eq!(config.usage.display, UsageDisplay::Used);
        assert_eq!(config.usage.layout, UsageLayout::Compact);
    }

    #[test]
    fn a_warn_level_out_of_range_is_reset_alone() {
        let (config, issues) = parse(json!({ "usage": { "warnAt": 150 } }));

        assert_eq!(keys(&issues), ["usage.warnAt"]);
        assert_eq!(config.usage.warn_at, DEFAULT_USAGE_WARN_AT);
        assert_eq!(config.usage.critical_at, DEFAULT_USAGE_CRITICAL_AT);
    }

    #[test]
    fn levels_that_contradict_each_other_are_reset_as_a_pair() {
        // A warning at 95 is above the default "almost out" at 90: neither setting alone can fix that.
        let (config, issues) = parse(json!({ "usage": { "warnAt": 95 } }));

        assert_eq!(keys(&issues), ["usage.thresholds"]);
        assert_eq!((config.usage.warn_at, config.usage.critical_at), (75, 90));
    }

    #[test]
    fn a_critical_level_below_the_warning_is_reset_as_a_pair() {
        let (config, issues) = parse(json!({ "usage": { "warnAt": 50, "criticalAt": 40 } }));

        assert_eq!(keys(&issues), ["usage.thresholds"]);
        assert_eq!((config.usage.warn_at, config.usage.critical_at), (75, 90));
    }

    #[test]
    fn orchestration_is_off_and_takes_the_defaults_until_the_user_sets_it() {
        let (config, issues) = parse(json!({}));
        assert!(issues.is_empty());
        assert_eq!(config.orchestration, OrchestrationConfig::default());
        assert!(!config.orchestration.enabled);
        assert!(!config.orchestration.release_finished_workers);
    }

    #[test]
    fn reads_the_orchestration_settings() {
        let (config, issues) = parse(json!({
            "orchestration": { "enabled": true, "releaseFinishedWorkers": true }
        }));
        assert!(issues.is_empty());
        assert!(config.orchestration.enabled);
        assert!(config.orchestration.release_finished_workers);
    }

    #[test]
    fn the_agent_worktree_and_model_are_chosen_per_worker_so_old_keys_are_not_read() {
        let (config, issues) = parse(json!({
            "orchestration": { "defaultAgent": "codex", "workerWorktree": "current" }
        }));
        assert!(issues.is_empty());
        assert_eq!(config.orchestration, OrchestrationConfig::default());
    }

    #[test]
    fn every_setting_is_a_field_of_the_default_config() {
        let defaults = default_json().expect("defaults");
        for setting in SETTINGS {
            if !matches!(setting.kind, Kind::Arguments) {
                assert!(
                    defaults.pointer(&pointer(setting.key)).is_some(),
                    "{}",
                    setting.key
                );
            }
        }
    }

    #[test]
    fn every_setting_has_an_example_and_every_example_is_a_setting() {
        let settings: Vec<&str> = SETTINGS.iter().map(|setting| setting.key).collect();
        let examples: Vec<&str> = EXAMPLES.iter().map(|(key, _, _)| *key).collect();
        assert_eq!(settings, examples);
    }

    #[test]
    fn every_setting_reads_its_valid_example_and_defaults_an_invalid_one() {
        let (default, _) = parse(json!({}));
        for &(key, valid, invalid) in EXAMPLES {
            let (config, issues) = parse(file_with(key, example(valid)));
            assert!(issues.is_empty(), "{key}: {issues:?}");
            assert_eq!(field(&config, key), Some(example(valid)), "{key}");

            let (config, issues) = parse(file_with(key, example(invalid)));
            assert!(
                issues
                    .iter()
                    .any(|issue| issue.key == key || issue.key.starts_with(&format!("{key}."))),
                "{key}: {issues:?}"
            );
            assert_eq!(field(&config, key), field(&default, key), "{key}");
        }
    }

    #[test]
    fn every_setting_is_checked_before_it_is_saved() {
        for &(key, valid, invalid) in EXAMPLES {
            let mut json = default_json().expect("defaults");
            set_at(&mut json, key, example(valid));
            assert!(check_config(&mut json, Path::new(HOME)).is_empty(), "{key}");

            set_at(&mut json, key, example(invalid));
            assert!(
                check_config(&mut json, Path::new(HOME))
                    .iter()
                    .any(|issue| issue.key.starts_with(key)),
                "{key}"
            );
        }
    }
}
