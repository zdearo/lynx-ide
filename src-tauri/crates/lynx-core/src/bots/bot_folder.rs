//! A bot's own folder, under `LYNX_HOME/bots/<id>/`. Its instructions and settings are plain files
//! the user can edit. Their names belong to Lynx, not to one provider, so a bot's files stay the
//! same when its provider changes.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Deserializer, Serialize};
use specta::Type;

use crate::bots::avatar_library;
use crate::bots::lynx_bot;
use crate::private_file;

/// The bot that exists until the bots screen can create more.
#[cfg(any(test, feature = "test-support"))]
pub const DEFAULT_BOT: &str = "ada";
/// The colours a bot can wear. The names match the ones the settings screen offers.
pub const COLORS: [&str; 8] = [
    "rose", "sky", "indigo", "violet", "amber", "green", "teal", "graphite",
];
/// The providers a bot can name. Grok is reserved until an engine is connected.
pub const PROVIDERS: [&str; 4] = ["claude", "chatgpt", "opencode", "grok"];
pub static INSTRUCTIONS_WRITING: Mutex<()> = Mutex::new(());
pub const INSTRUCTIONS_FILE: &str = "INSTRUCTIONS.md";
pub const SETTINGS_FILE: &str = "bot.json";
/// The bot's own area, the only part of its folder it may write. Its settings stay outside it.
static SETTINGS_WRITE: Mutex<()> = Mutex::new(());
const MAX_NAME: usize = 40;
const MAX_TITLE: usize = 120;
const MAX_INSTRUCTIONS: usize = 24_000;
const MAX_MODEL: usize = 256;
const MAX_TEAM: usize = 24;
/// Written once, when the folder is first made. After that the file belongs to the user.
const DEFAULT_INSTRUCTIONS: &str = "Você é a Ada, uma assistente pessoal de rotina. Você não é um agente de programação: não escreve nem altera código, e responde em português, de forma breve.";

/// A project the person let a bot read and coordinate workers in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    pub id: String,
    pub name: String,
}

/// How the person dressed the bot's avatar. Absent fields are derived from the bot, as before.
/// The ids are the screen's: it ignores one it does not know.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BotFace {
    pub shape: Option<String>,
    pub color: Option<String>,
    pub mood: Option<String>,
    pub eyes: Option<String>,
    /// The custom definitions this face names, so it travels with the bot. The backend fills it.
    #[serde(default)]
    pub kept: Option<KeptLooks>,
}

/// Definitions as JSON, untrusted like the library's files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct KeptLooks {
    pub shape: Option<String>,
    pub color: Option<String>,
    pub mood: Option<String>,
}

/// A hand-edited `face` that does not parse is dropped, not the whole bot.
fn lenient_face<'de, D: Deserializer<'de>>(source: D) -> Result<Option<BotFace>, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(source)?).ok())
}

/// What the bot's `bot.json` says. A file that lacks a field gets the default for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BotSettings {
    pub name: String,
    /// A short description separate from the bot's instructions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub color: String,
    #[serde(
        deserialize_with = "lenient_face",
        skip_serializing_if = "Option::is_none"
    )]
    pub face: Option<BotFace>,
    pub provider: String,
    pub model: Option<String>,
    /// Whether MCP actions ask the person before running.
    #[serde(default)]
    pub approval_mode: ApprovalMode,
    /// The team the bot belongs to, a label shown beside it. Absent: no team.
    pub team: Option<String>,
    /// Optional routing context. This never gives the bot access to a project.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_project_id: Option<String>,
    /// The registered projects the person let this bot read and coordinate workers in.
    #[serde(default)]
    pub projects: Vec<Grant>,
    /// The command patterns the person let this bot run, like `minha-cli *`.
    pub commands: Vec<String>,
    /// Old "Own workspace" switch. Nothing reads it; kept so a saved profile does not lose it.
    pub workspace: bool,
    /// Old profiles had split grants. Only an absent canonical projects list reads these.
    #[serde(default, skip_serializing)]
    repos: Vec<Grant>,
    #[serde(default, skip_serializing)]
    workers: Vec<Grant>,
}

impl Default for BotSettings {
    fn default() -> Self {
        Self {
            name: "Ada".to_owned(),
            title: None,
            color: "rose".to_owned(),
            face: None,
            provider: "claude".to_owned(),
            model: None,
            approval_mode: ApprovalMode::Ask,
            team: None,
            default_project_id: None,
            projects: Vec::new(),
            commands: Vec::new(),
            workspace: false,
            repos: Vec::new(),
            workers: Vec::new(),
        }
    }
}

/// The bot-wide approval choice. Project access remains a separate scope grant.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ApprovalMode {
    #[default]
    Ask,
    Autonomous,
}

/// A bot as the bots screen lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BotSummary {
    pub id: String,
    pub name: String,
    pub color: String,
    pub face: Option<BotFace>,
    pub provider: String,
    pub model: Option<String>,
    pub team: Option<String>,
    /// The bot that comes with Lynx: the person cannot change or delete it.
    #[serde(default)]
    pub builtin: bool,
}

/// What the form asks for when a bot is created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct NewBot {
    pub name: String,
    pub color: String,
    pub face: Option<BotFace>,
    pub provider: String,
    pub model: Option<String>,
    pub instructions: String,
    pub team: Option<String>,
}

/// A bot as its details tab shows it: the summary, the instructions the user wrote, and its folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BotDetail {
    pub id: String,
    pub name: String,
    pub title: Option<String>,
    pub color: String,
    pub face: Option<BotFace>,
    pub provider: String,
    pub model: Option<String>,
    pub instructions: String,
    pub folder: String,
    pub team: Option<String>,
}

/// What the details tab changes in a bot's setup: the engine, the model it names, and its team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BotSetup {
    pub provider: String,
    pub model: Option<String>,
    pub team: Option<String>,
}

/// The harmless profile fields a bot may adjust for itself. An empty model or team label resets it.
pub struct BotSelfProfile {
    pub name: Option<String>,
    pub title: Option<String>,
    pub color: Option<String>,
    pub model: Option<String>,
    pub team: Option<String>,
}

/// The identity fields edited at the top of the bot details form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BotProfile {
    pub name: String,
    pub title: Option<String>,
    /// Absent keeps the avatar as it is; an empty one goes back to the derived one.
    pub face: Option<BotFace>,
}

/// Where every bot's folder lives, so the commands can find them.
pub struct BotsRoot(pub PathBuf);

#[derive(Debug, thiserror::Error)]
pub enum BotError {
    #[error("the Lynx bot comes with the app: only its model can change")]
    BuiltIn,
    #[error("the bot name needs 1 to 40 characters, with letters or digits")]
    InvalidName,
    #[error("the title can be at most 120 characters")]
    InvalidTitle,
    #[error("that colour is not one Lynx offers")]
    InvalidColor,
    #[error("that avatar choice is not valid")]
    InvalidFace,
    #[error("that avatar definition is not valid: {0}")]
    InvalidLook(String),
    #[error("that provider is not one Lynx knows")]
    InvalidProvider,
    #[error("the instructions need 1 to 24000 characters")]
    InvalidInstructions,
    #[error("the bot is answering: change it once its reply is written")]
    Busy,
    #[error("there is no channel with that id")]
    UnknownChannel,
    #[error("a channel needs a name of 1 to 40 characters, with letters or digits")]
    InvalidChannel,
    #[error("a channel with that name already exists")]
    ChannelExists,
    #[error("the channel is answering: wait until its reply is written")]
    ChannelBusy,
    #[error("there is no access request waiting for an answer with that id")]
    UnknownRequest,
    #[error("that message was not interrupted, so there is nothing to retry")]
    NotInterrupted,
    #[error("the answer to that message was interrupted: retry it on purpose")]
    TurnInterrupted,
    #[error("that message is not waiting in the queue: it started, was answered, or was cancelled")]
    NotQueued,
    #[error("that project is no longer registered in Lynx")]
    UnknownRepo,
    #[error("this old request cannot restore project access; ask for project access again")]
    ProjectAccessRequired,
    #[error("could not update the bot's project team: {0}")]
    ProjectTeam(String),
    #[error("the model name is longer than 256 characters")]
    InvalidModel,
    #[error("the team name is longer than 24 characters")]
    InvalidTeam,
    #[error("that folder is not a skill: it needs a SKILL.md with a name and a description")]
    InvalidSkill,
    #[error("the skill has a link, which Lynx does not copy")]
    SkillLink,
    #[error("a skill can have up to 200 files and 2 MB")]
    SkillTooLarge,
    #[error("the bot already has a skill with that name")]
    SkillExists,
    #[error("the bot has no skill with that name")]
    UnknownSkill,
    #[error("the name lynx is kept for the skill Lynx writes for the bot's tools")]
    ReservedSkill,
    #[error("the MCP servers are not valid: {0}")]
    InvalidMcp(String),
    #[error("the configuration request is invalid: {0}")]
    InvalidConfiguration(String),
    #[error("the bot has no MCP server with that name")]
    UnknownMcp,
    #[error("there is no approval waiting with that id in this conversation")]
    UnknownApproval,
    #[error("the approval rule is not valid: {0}")]
    InvalidApprovalRule(String),
    #[error("the key is empty, has spaces, or is longer than 512 characters")]
    InvalidKey,
    #[error("that command pattern is not allowed: {0}")]
    InvalidCommand(String),
    #[error("the memory note is not valid: {0}")]
    InvalidMemory(String),
    #[error("there is no thread with that id")]
    UnknownThread,
    #[error("a thread title has up to 60 characters")]
    InvalidThreadTitle,
    #[error("could not read or write the bot's folder: {0}")]
    Io(#[from] io::Error),
    #[error("there is no bot with that id")]
    UnknownBot,
    #[error("attach a valid PNG up to 4 MiB and 4096 pixels per side")]
    InvalidImage,
    #[error("that image is not available in this conversation")]
    ImageUnavailable,
    #[error("images cannot be published from a protected or inactive turn")]
    ImagePublicationDenied,
    #[error("a message needs 1 to 4000 characters")]
    InvalidMessage,
    #[error("the conversation file cannot be read, so it was left as it is: {0}")]
    Conversation(#[from] serde_json::Error),
    #[error("could not read or write the conversation database: {0}")]
    ConversationStore(#[from] rusqlite::Error),
    #[error("this conversation was created by a newer version of Lynx")]
    ConversationVersion,
    #[error("this position is no longer in the conversation")]
    UnknownHistoryCursor,
}

pub struct BotFolder {
    dir: PathBuf,
}

impl BotFolder {
    /// Opens a bot's folder, making it with its default files when it does not exist yet.
    pub fn open(bots_dir: &Path, id: &str) -> io::Result<Self> {
        if !valid_id(id) {
            return Err(io::Error::new(ErrorKind::InvalidInput, "invalid bot id"));
        }
        let dir = bots_dir.join(id);
        fs::create_dir_all(&dir)?;
        write_if_missing(&dir.join(INSTRUCTIONS_FILE), DEFAULT_INSTRUCTIONS)?;
        let settings =
            serde_json::to_string_pretty(&BotSettings::default()).map_err(io::Error::other)?;
        write_if_missing(&dir.join(SETTINGS_FILE), &settings)?;
        Ok(Self { dir })
    }

    /// Opens a bot that exists. Unlike `open`, it never makes a folder, so a wrong id cannot make a bot.
    pub fn existing(bots_dir: &Path, id: &str) -> Result<Self, BotError> {
        if !valid_id(id) || !bots_dir.join(id).join(SETTINGS_FILE).is_file() {
            return Err(BotError::UnknownBot);
        }
        Ok(Self {
            dir: bots_dir.join(id),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn instructions(&self) -> io::Result<String> {
        fs::read_to_string(self.dir.join(INSTRUCTIONS_FILE))
    }

    pub fn settings(&self) -> io::Result<BotSettings> {
        read_settings(&self.dir.join(SETTINGS_FILE))
    }
}

/// Every bot in `bots_dir`. A folder whose `bot.json` cannot be read is left out, with a log line,
/// so one broken bot does not hide the others.
pub fn list(bots_dir: &Path) -> Result<Vec<BotSummary>, BotError> {
    let entries = match fs::read_dir(bots_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut bots = Vec::new();
    for entry in entries {
        let entry = entry?;
        let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !valid_id(&id) || !entry.path().is_dir() {
            continue;
        }
        match read_settings(&entry.path().join(SETTINGS_FILE)) {
            Ok(settings) => bots.push(summary(id, settings)),
            Err(error) => log::warn!("bot {id} is left out of the list: {error}"),
        }
    }
    bots.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    Ok(bots)
}

/// Makes a bot's folder and its two files. A name already taken gets the next free folder, so no
/// existing bot is overwritten.
pub fn create(bots_dir: &Path, bot: NewBot) -> Result<BotSummary, BotError> {
    let settings = settings_for_new(&bot)?;
    let base = slug(&settings.name);
    fs::create_dir_all(bots_dir)?;
    let (id, dir) = claim_folder(bots_dir, &base)?;
    // IDs can be reused after deletion, but owner-approved machine access never transfers.
    if let Err(error) = super::bot_execution_policy::initialize_new_bot(bots_dir, &id) {
        let _ = fs::remove_dir(&dir);
        return Err(io::Error::other(error).into());
    }
    // A half-written bot leaves no folder and no policy record behind.
    if let Err(error) = write_new(&dir, &settings, &bot.instructions) {
        let _ = fs::remove_dir_all(&dir);
        let _ = super::bot_execution_policy::remove_bot(bots_dir, &id);
        return Err(error);
    }
    Ok(summary(id, settings))
}

/// One approval can create one bot, even if saving the approval status has to be retried.
pub fn create_for_request(
    bots_dir: &Path,
    request: &str,
    bot: NewBot,
) -> Result<BotSummary, BotError> {
    let request = uuid::Uuid::parse_str(request).map_err(|_| BotError::UnknownRequest)?;
    let id = format!("requested-{}", request.simple());
    let settings = settings_for_new(&bot)?;
    let destination = bots_dir.join(&id);
    if destination.exists() {
        let folder = BotFolder::existing(bots_dir, &id)?;
        return Ok(summary(id, folder.settings()?));
    }
    super::bot_execution_policy::initialize_new_bot(bots_dir, &id).map_err(io::Error::other)?;
    // The staging folder is dropped with its tempdir; the policy record must go with it.
    let staged = (|| -> Result<(), BotError> {
        let staging = tempfile::Builder::new()
            .prefix(".new-bot-")
            .tempdir_in(bots_dir)?;
        write_new(staging.path(), &settings, &bot.instructions)?;
        fs::rename(staging.path(), destination)?;
        Ok(())
    })();
    if let Err(error) = staged {
        let _ = super::bot_execution_policy::remove_bot(bots_dir, &id);
        return Err(error);
    }
    Ok(summary(id, settings))
}

pub fn validate_new(bot: &NewBot) -> Result<(), BotError> {
    settings_for_new(bot).map(|_| ())
}

fn settings_for_new(bot: &NewBot) -> Result<BotSettings, BotError> {
    let name = bot.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > MAX_NAME || slug(&name).is_empty() {
        return Err(BotError::InvalidName);
    }
    if !COLORS.contains(&bot.color.as_str()) {
        return Err(BotError::InvalidColor);
    }
    if !PROVIDERS.contains(&bot.provider.as_str()) {
        return Err(BotError::InvalidProvider);
    }
    check_instructions(&bot.instructions)?;
    let team = team_of(bot.team.clone())?;
    let model = model_of(bot.model.clone())?;
    let face = face_of(bot.face.clone())?;
    Ok(BotSettings {
        name,
        title: None,
        color: bot.color.clone(),
        face,
        provider: bot.provider.clone(),
        model,
        approval_mode: ApprovalMode::Ask,
        team,
        default_project_id: None,
        projects: Vec::new(),
        commands: Vec::new(),
        workspace: false,
        repos: Vec::new(),
        workers: Vec::new(),
    })
}

fn write_new(dir: &Path, settings: &BotSettings, instructions: &str) -> Result<(), BotError> {
    fs::write(dir.join(INSTRUCTIONS_FILE), instructions)?;
    let text = serde_json::to_string_pretty(settings).map_err(io::Error::other)?;
    fs::write(dir.join(SETTINGS_FILE), text)?;
    Ok(())
}

/// The instructions a bot is given: something to say, and no more than the limit.
pub fn check_instructions(instructions: &str) -> Result<(), BotError> {
    let length = instructions.trim().chars().count();
    if length == 0 || length > MAX_INSTRUCTIONS {
        return Err(BotError::InvalidInstructions);
    }
    Ok(())
}

/// Replaces a bot's instructions. The next message the bot answers already uses them.
pub fn update_instructions(
    bots_dir: &Path,
    id: &str,
    instructions: &str,
) -> Result<BotDetail, BotError> {
    refuse_builtin(id)?;
    check_instructions(instructions)?;
    let folder = BotFolder::existing(bots_dir, id)?;
    let _guard = INSTRUCTIONS_WRITING
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    private_file::write(
        &folder.dir().join(INSTRUCTIONS_FILE),
        instructions.trim().as_bytes(),
    )?;
    detail(bots_dir, id)
}

/// Changes a bot's engine, model and team. Its name, colour and instructions stay as they are.
pub fn update_setup(bots_dir: &Path, id: &str, setup: BotSetup) -> Result<BotDetail, BotError> {
    if !PROVIDERS.contains(&setup.provider.as_str()) {
        return Err(BotError::InvalidProvider);
    }
    let model = model_of(setup.model)?;
    let team = team_of(setup.team)?;
    if lynx_bot::is_lynx(id) && (setup.provider != "claude" || team.is_some()) {
        return Err(BotError::BuiltIn);
    }
    edit_settings(bots_dir, id, |settings| {
        settings.provider = setup.provider;
        settings.model = model;
        settings.team = team;
    })?;
    detail(bots_dir, id)
}

/// Changes only the bot's display profile. Provider, permissions and approval mode stay user-controlled.
pub fn update_self_profile(
    bots_dir: &Path,
    id: &str,
    profile: BotSelfProfile,
) -> Result<BotDetail, BotError> {
    refuse_builtin(id)?;
    let name = profile
        .name
        .map(|name| {
            let name = name.trim().to_owned();
            if name.is_empty() || name.chars().count() > MAX_NAME || slug(&name).is_empty() {
                return Err(BotError::InvalidName);
            }
            Ok(name)
        })
        .transpose()?;
    let title = profile.title.map(title_of).transpose()?;
    let color = profile
        .color
        .map(|color| {
            if !COLORS.contains(&color.as_str()) {
                return Err(BotError::InvalidColor);
            }
            Ok(color)
        })
        .transpose()?;
    let model = profile
        .model
        .map(|model| model_of(Some(model)))
        .transpose()?;
    let team = profile.team.map(|team| team_of(Some(team))).transpose()?;
    edit_settings(bots_dir, id, |settings| {
        if let Some(name) = name {
            settings.name = name;
        }
        if let Some(title) = title {
            settings.title = title;
        }
        if let Some(color) = color {
            settings.color = color;
            // A colour asked for now wins over the one picked for the avatar.
            if let Some(face) = &mut settings.face {
                face.color = None;
            }
        }
        if let Some(model) = model {
            settings.model = model;
        }
        if let Some(team) = team {
            settings.team = team;
        }
    })?;
    detail(bots_dir, id)
}

/// Updates the bot's name and short description from its details form.
pub fn update_profile(
    bots_dir: &Path,
    id: &str,
    profile: BotProfile,
) -> Result<BotDetail, BotError> {
    refuse_builtin(id)?;
    let name = profile.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > MAX_NAME || slug(&name).is_empty() {
        return Err(BotError::InvalidName);
    }
    let title = profile.title.map(title_of).transpose()?.flatten();
    let face = profile.face.map(|face| face_of(Some(face))).transpose()?;
    edit_settings(bots_dir, id, |settings| {
        settings.name = name;
        settings.title = title;
        if let Some(face) = face {
            settings.face = face;
        }
    })?;
    detail(bots_dir, id)
}

fn title_of(title: String) -> Result<Option<String>, BotError> {
    let title = title.trim();
    if title.chars().count() > MAX_TITLE {
        return Err(BotError::InvalidTitle);
    }
    Ok((!title.is_empty()).then(|| title.to_owned()))
}

fn refuse_builtin(id: &str) -> Result<(), BotError> {
    if lynx_bot::is_lynx(id) {
        return Err(BotError::BuiltIn);
    }
    Ok(())
}

/// The folder of a bot that exists, for the features that keep their files in it. Never makes one.
pub fn folder_of(bots_dir: &Path, id: &str) -> Result<PathBuf, BotError> {
    Ok(BotFolder::existing(bots_dir, id)?.dir().to_path_buf())
}

/// The repositories a bot may read, as the person granted them.
pub fn grants(bots_dir: &Path, id: &str) -> Result<Vec<Grant>, BotError> {
    Ok(BotFolder::existing(bots_dir, id)?.settings()?.projects)
}

pub fn approval_mode(bots_dir: &Path, id: &str) -> Result<ApprovalMode, BotError> {
    Ok(BotFolder::existing(bots_dir, id)?.settings()?.approval_mode)
}

pub fn set_approval_mode(
    bots_dir: &Path,
    id: &str,
    mode: ApprovalMode,
) -> Result<ApprovalMode, BotError> {
    edit_settings(bots_dir, id, |settings| settings.approval_mode = mode)?;
    approval_mode(bots_dir, id)
}

/// Lets a bot read a project and coordinate workers there.
pub fn grant(bots_dir: &Path, id: &str, grant: Grant) -> Result<(), BotError> {
    grant_after_preparing(bots_dir, id, grant, || Ok(()), |_| {})
}

/// Prepare the Team before making a new grant visible. If the settings write fails, undo only
/// the Team membership created for this attempt, not a pre-existing member or grant.
pub fn grant_after_preparing<T>(
    bots_dir: &Path,
    id: &str,
    grant: Grant,
    prepare: impl FnOnce() -> Result<T, BotError>,
    rollback: impl FnOnce(T),
) -> Result<(), BotError> {
    let _guard = SETTINGS_WRITE
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let folder = BotFolder::existing(bots_dir, id)?;
    let mut settings = folder.settings()?;
    let prepared = prepare()?;
    if !settings.projects.iter().any(|known| known.id == grant.id) {
        settings.projects.push(grant);
        if let Err(error) = write_settings(&folder, &settings) {
            rollback(prepared);
            return Err(error);
        }
    }
    Ok(())
}

/// Takes back all project access, including worker coordination.
pub fn revoke(bots_dir: &Path, id: &str, repo_id: &str) -> Result<(), BotError> {
    edit_settings(bots_dir, id, |settings| {
        settings.projects.retain(|known| known.id != repo_id);
    })
}

/// Changes a bot's `bot.json` in one step and keeps the rest of it as it was.
pub fn edit_settings(
    bots_dir: &Path,
    id: &str,
    change: impl FnOnce(&mut BotSettings),
) -> Result<(), BotError> {
    let _guard = SETTINGS_WRITE
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let folder = BotFolder::existing(bots_dir, id)?;
    let mut settings = folder.settings()?;
    change(&mut settings);
    write_settings(&folder, &settings)
}

fn write_settings(folder: &BotFolder, settings: &BotSettings) -> Result<(), BotError> {
    let text = serde_json::to_string_pretty(settings).map_err(io::Error::other)?;
    private_file::write(&folder.dir().join(SETTINGS_FILE), text.as_bytes())?;
    Ok(())
}

/// Removes a bot's folder with its settings, instructions and conversation. Nothing outside it is touched.
pub fn delete(bots_dir: &Path, id: &str) -> Result<(), BotError> {
    refuse_builtin(id)?;
    let folder = BotFolder::existing(bots_dir, id)?;
    fs::remove_dir_all(folder.dir())?;
    Ok(())
}

/// One bot for the details tab: its settings, the instructions the user wrote, and where the folder is.
pub fn detail(bots_dir: &Path, id: &str) -> Result<BotDetail, BotError> {
    let folder = BotFolder::existing(bots_dir, id)?;
    let settings = folder.settings()?;
    let instructions = folder.instructions()?;
    let folder_path = folder.dir().display().to_string();
    let BotSummary {
        id,
        name,
        color,
        face,
        provider,
        model,
        team,
        builtin: _,
    } = summary(id.to_owned(), settings);
    let title = folder.settings()?.title;
    Ok(BotDetail {
        id,
        name,
        title,
        color,
        face,
        provider,
        model,
        instructions,
        folder: folder_path,
        team,
    })
}

fn summary(id: String, settings: BotSettings) -> BotSummary {
    let builtin = lynx_bot::is_lynx(&id);
    let name = if builtin {
        lynx_bot::NAME.to_owned()
    } else if settings.name.trim().is_empty() {
        id.clone()
    } else {
        settings.name
    };
    BotSummary {
        id,
        name,
        color: settings.color,
        face: if builtin {
            Some(lynx_bot::face())
        } else {
            settings.face
        },
        provider: settings.provider,
        model: settings.model,
        team: settings.team,
        builtin,
    }
}

/// The avatar choice as it is stored: short ids (`custom:<id>` for a shape of the library), or
/// nothing at all.
fn face_of(face: Option<BotFace>) -> Result<Option<BotFace>, BotError> {
    let Some(mut face) = face else {
        return Ok(None);
    };
    face.kept = face.kept.take().and_then(avatar_library::checked);
    let valid = |id: &str| {
        (1..=48).contains(&id.len())
            && id.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-:".contains(&byte)
            })
    };
    if [&face.shape, &face.color, &face.mood, &face.eyes]
        .into_iter()
        .flatten()
        .any(|id| !valid(id))
    {
        return Err(BotError::InvalidFace);
    }
    Ok((face != BotFace::default()).then_some(face))
}

/// Changes the face of every bot that `change` says to, for a library entry edited or deleted.
pub(crate) fn edit_faces(
    bots_dir: &Path,
    mut change: impl FnMut(&mut BotFace) -> bool,
) -> Result<(), BotError> {
    if !bots_dir.is_dir() {
        return Ok(());
    }
    for bot in list(bots_dir)? {
        let Some(mut face) = bot.face else { continue };
        if change(&mut face) {
            edit_settings(bots_dir, &bot.id, |settings| {
                settings.face = (face != BotFace::default()).then_some(face);
            })?;
        }
    }
    Ok(())
}

/// The model a bot names, trimmed; a blank one means the provider's default.
fn model_of(model: Option<String>) -> Result<Option<String>, BotError> {
    let model = model
        .map(|model| model.trim().to_owned())
        .filter(|model| !model.is_empty());
    if model
        .as_deref()
        .is_some_and(|model| model.chars().count() > MAX_MODEL)
    {
        return Err(BotError::InvalidModel);
    }
    Ok(model)
}

/// The team a bot is given, trimmed; a blank one means no team.
fn team_of(team: Option<String>) -> Result<Option<String>, BotError> {
    let team = team
        .map(|team| team.trim().to_owned())
        .filter(|team| !team.is_empty());
    if team
        .as_deref()
        .is_some_and(|team| team.chars().count() > MAX_TEAM)
    {
        return Err(BotError::InvalidTeam);
    }
    Ok(team)
}

/// Makes the folder for `base`, or the first free `base-2`, `base-3`, … when it is taken.
fn claim_folder(bots_dir: &Path, base: &str) -> io::Result<(String, PathBuf)> {
    for number in 1..=999 {
        let id = if number == 1 {
            base.to_owned()
        } else {
            format!("{base}-{number}")
        };
        if lynx_bot::is_lynx(&id) {
            continue;
        }
        let dir = bots_dir.join(&id);
        match fs::create_dir(&dir) {
            Ok(()) => return Ok((id, dir)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        ErrorKind::AlreadyExists,
        "no free folder name for this bot",
    ))
}

/// The plain letter of the accented ones a Latin name usually has, so "João" is `joao`.
fn without_accent(c: char) -> char {
    match c.to_lowercase().next().unwrap_or(c) {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        _ => c,
    }
}

/// A folder name made from the bot's name: lowercase letters and digits, dashes between words.
pub fn slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars().map(without_accent) {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    slug.trim_end_matches('-').chars().take(MAX_NAME).collect()
}

fn read_settings(path: &Path) -> io::Result<BotSettings> {
    let text = fs::read_to_string(path)?;
    let mut settings: BotSettings = serde_json::from_str(&text).map_err(io::Error::other)?;
    if !settings.repos.is_empty() || !settings.workers.is_empty() {
        // A present projects field, even empty, is authoritative. Do not give access back from
        // obsolete split fields after the user has removed it from the canonical list.
        #[derive(Deserialize)]
        struct ProjectMarker {
            #[serde(default)]
            projects: Option<serde::de::IgnoredAny>,
        }
        let legacy = serde_json::from_str::<ProjectMarker>(&text)
            .map_err(io::Error::other)?
            .projects
            .is_none();
        let split = settings.repos.drain(..).chain(settings.workers.drain(..));
        if legacy {
            for grant in split {
                if !settings.projects.iter().any(|known| known.id == grant.id) {
                    settings.projects.push(grant);
                }
            }
        } else {
            drop(split);
        }
    }
    Ok(settings)
}

/// Lowercase letters, digits and dashes. A folder name must not reach outside `bots/`.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn write_if_missing(path: &Path, contents: &str) -> io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    fs::write(path, contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_accented_name_keeps_its_letters_in_the_folder() {
        assert_eq!(slug("João Ávila"), "joao-avila");
        assert_eq!(slug("Conceição"), "conceicao");
    }

    #[test]
    fn a_face_is_kept_and_a_broken_one_does_not_lose_the_bot() {
        let bots = tempfile::tempdir().unwrap();
        let face = BotFace {
            shape: Some("custom:box-2".to_owned()),
            mood: Some("happy".to_owned()),
            ..BotFace::default()
        };
        let made = create(
            bots.path(),
            NewBot {
                face: Some(face.clone()),
                ..new_bot("Ada")
            },
        )
        .unwrap();
        assert_eq!(made.face, Some(face));
        let cleared = update_profile(
            bots.path(),
            &made.id,
            BotProfile {
                name: "Ada".to_owned(),
                title: None,
                face: Some(BotFace::default()),
            },
        )
        .unwrap();
        assert_eq!(cleared.face, None);
        // A face saved before the shapes changed loses what no longer exists, not the bot.
        fs::write(
            bots.path().join(&made.id).join(SETTINGS_FILE),
            r#"{"name":"Ada","face":{"shape":"fantome","expression":"triste"}}"#,
        )
        .unwrap();
        assert_eq!(
            list(bots.path()).unwrap()[0].face.as_ref().unwrap().mood,
            None
        );
        fs::write(
            bots.path().join(&made.id).join(SETTINGS_FILE),
            r#"{"name":"Ada","face":{"shape":5}}"#,
        )
        .unwrap();
        assert_eq!(list(bots.path()).unwrap()[0].face, None);
    }

    fn new_bot(name: &str) -> NewBot {
        NewBot {
            name: name.to_owned(),
            color: "sky".to_owned(),
            face: None,
            provider: "claude".to_owned(),
            model: None,
            instructions: "Cuide da agenda.".to_owned(),
            team: None,
        }
    }

    #[test]
    fn a_team_is_trimmed_and_a_blank_one_means_none() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut with_team = new_bot("Bento");
        with_team.team = Some("  infra ".to_owned());
        let created = create(dir.path(), with_team).expect("create");
        let mut blank = new_bot("Dev");
        blank.team = Some("   ".to_owned());
        let no_team = create(dir.path(), blank).expect("create");

        assert_eq!(created.team.as_deref(), Some("infra"));
        assert_eq!(no_team.team, None);
        assert_eq!(
            detail(dir.path(), &created.id)
                .expect("detail")
                .team
                .as_deref(),
            Some("infra")
        );
    }

    #[test]
    fn a_team_longer_than_24_characters_is_refused() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut bot = new_bot("Bento");
        bot.team = Some("a".repeat(25));

        assert!(matches!(
            create(dir.path(), bot),
            Err(BotError::InvalidTeam)
        ));
    }

    #[test]
    fn the_setup_changes_engine_model_and_team_and_keeps_the_rest() {
        let dir = tempfile::tempdir().expect("temp dir");
        let created = create(dir.path(), new_bot("Bento")).expect("create");

        let updated = update_setup(
            dir.path(),
            &created.id,
            BotSetup {
                provider: "claude".to_owned(),
                model: Some("  claude-haiku-5-5 ".to_owned()),
                team: Some(" dados ".to_owned()),
            },
        )
        .expect("update");

        assert_eq!(updated.model.as_deref(), Some("claude-haiku-5-5"));
        assert_eq!(updated.team.as_deref(), Some("dados"));
        assert_eq!(updated.name, "Bento");
        assert_eq!(updated.instructions, "Cuide da agenda.");
        assert!(matches!(
            update_setup(
                dir.path(),
                &created.id,
                BotSetup {
                    provider: "gemini".to_owned(),
                    model: None,
                    team: None,
                },
            ),
            Err(BotError::InvalidProvider)
        ));
    }

    #[test]
    fn a_new_folder_gets_the_default_files() {
        let dir = tempfile::tempdir().expect("temp dir");

        let folder = BotFolder::open(dir.path(), DEFAULT_BOT).expect("open");

        assert_eq!(
            folder.instructions().expect("instructions"),
            DEFAULT_INSTRUCTIONS
        );
        assert_eq!(folder.settings().expect("settings"), BotSettings::default());
    }

    #[test]
    fn split_project_lists_migrate_but_never_override_the_canonical_list() {
        let dir = tempfile::tempdir().unwrap();
        let bot = BotFolder::open(dir.path(), DEFAULT_BOT).unwrap();
        let file = bot.dir().join(SETTINGS_FILE);
        fs::write(
            &file,
            r#"{"repos":[{"id":"one","name":"One"}],"workers":[{"id":"one","name":"Alias"},{"id":"two","name":"Two"}]}"#,
        )
        .unwrap();
        let ids = |grants: Vec<Grant>| grants.into_iter().map(|g| g.id).collect::<Vec<_>>();
        assert_eq!(
            ids(grants(dir.path(), DEFAULT_BOT).unwrap()),
            ["one", "two"]
        );
        revoke(dir.path(), DEFAULT_BOT, "two").unwrap();
        let written: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert!(written.get("repos").is_none());
        assert!(written.get("workers").is_none());
        assert_eq!(ids(grants(dir.path(), DEFAULT_BOT).unwrap()), ["one"]);

        fs::write(
            &file,
            r#"{"projects":[],"repos":[{"id":"old","name":"Old"}],"workers":[{"id":"two","name":"Two"}]}"#,
        )
        .unwrap();
        assert!(grants(dir.path(), DEFAULT_BOT).unwrap().is_empty());
    }

    #[test]
    fn default_project_is_context_only_and_survives_other_profile_changes() {
        let dir = tempfile::tempdir().expect("temp dir");
        let bot = BotFolder::open(dir.path(), DEFAULT_BOT).expect("open");
        assert!(bot.settings().unwrap().default_project_id.is_none());
        edit_settings(dir.path(), DEFAULT_BOT, |settings| {
            settings.default_project_id = Some("project-two".into());
        })
        .unwrap();
        assert!(grants(dir.path(), DEFAULT_BOT).unwrap().is_empty());
        update_setup(
            dir.path(),
            DEFAULT_BOT,
            BotSetup {
                provider: "claude".into(),
                model: None,
                team: Some("Docs".into()),
            },
        )
        .unwrap();
        assert_eq!(
            bot.settings().unwrap().default_project_id.as_deref(),
            Some("project-two")
        );

        grant(
            dir.path(),
            DEFAULT_BOT,
            Grant {
                id: "project-two".into(),
                name: "Docs".into(),
            },
        )
        .unwrap();
        revoke(dir.path(), DEFAULT_BOT, "project-two").unwrap();
        let reloaded = BotFolder::existing(dir.path(), DEFAULT_BOT)
            .unwrap()
            .settings()
            .unwrap();
        assert_eq!(reloaded.default_project_id.as_deref(), Some("project-two"));
        assert!(reloaded.projects.is_empty());
    }

    #[test]
    fn what_the_user_wrote_is_kept_when_the_folder_opens_again() {
        let dir = tempfile::tempdir().expect("temp dir");
        let folder = BotFolder::open(dir.path(), DEFAULT_BOT).expect("open");
        fs::write(folder.dir().join(INSTRUCTIONS_FILE), "Minhas regras").expect("write");

        let again = BotFolder::open(dir.path(), DEFAULT_BOT).expect("reopen");

        assert_eq!(again.instructions().expect("instructions"), "Minhas regras");
    }

    #[test]
    fn a_bot_id_cannot_reach_outside_the_bots_folder() {
        let dir = tempfile::tempdir().expect("temp dir");

        for id in ["", "../escape", "Ada", "a/b", "a b"] {
            assert!(
                BotFolder::open(dir.path(), id).is_err(),
                "{id:?} should be refused"
            );
        }
    }

    #[test]
    fn a_created_bot_is_listed_with_its_files() {
        let dir = tempfile::tempdir().expect("temp dir");

        let created = create(dir.path(), new_bot("Ada Lovelace")).expect("create");

        assert_eq!(created.id, "ada-lovelace");
        assert_eq!(created.name, "Ada Lovelace");
        let listed = list(dir.path()).expect("list");
        assert_eq!(listed, vec![created]);
        let folder = BotFolder::open(dir.path(), "ada-lovelace").expect("open");
        assert_eq!(
            folder.instructions().expect("instructions"),
            "Cuide da agenda."
        );
    }

    #[test]
    fn a_name_taken_twice_gets_its_own_folder() {
        let dir = tempfile::tempdir().expect("temp dir");

        let first = create(dir.path(), new_bot("Bento")).expect("first");
        let second = create(dir.path(), new_bot("Bento")).expect("second");

        assert_eq!(first.id, "bento");
        assert_eq!(second.id, "bento-2");
        assert_eq!(list(dir.path()).expect("list").len(), 2);
    }

    #[test]
    fn a_name_without_letters_or_digits_is_refused() {
        let dir = tempfile::tempdir().expect("temp dir");

        assert!(matches!(
            create(dir.path(), new_bot("  ")),
            Err(BotError::InvalidName)
        ));
        assert!(matches!(
            create(dir.path(), new_bot("!!!")),
            Err(BotError::InvalidName)
        ));
    }

    #[test]
    fn an_unknown_colour_or_provider_is_refused() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut colour = new_bot("Bento");
        colour.color = "neon".to_owned();
        let mut provider = new_bot("Bento");
        provider.provider = "unknown".to_owned();

        assert!(matches!(
            create(dir.path(), colour),
            Err(BotError::InvalidColor)
        ));
        assert!(matches!(
            create(dir.path(), provider),
            Err(BotError::InvalidProvider)
        ));
    }

    #[test]
    fn a_broken_bot_is_left_out_and_the_others_stay() {
        let dir = tempfile::tempdir().expect("temp dir");
        create(dir.path(), new_bot("Bento")).expect("create");
        fs::create_dir(dir.path().join("quebrado")).expect("folder");
        fs::write(
            dir.path().join("quebrado").join(SETTINGS_FILE),
            "não é json",
        )
        .expect("write");

        let listed = list(dir.path()).expect("list");

        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "bento");
    }

    #[test]
    fn new_instructions_replace_the_old_ones_and_blank_ones_are_refused() {
        let dir = tempfile::tempdir().expect("temp dir");
        let created = create(dir.path(), new_bot("Bento")).expect("create");

        let updated =
            update_instructions(dir.path(), &created.id, "  Organize o dia.  ").expect("update");

        assert_eq!(updated.instructions, "Organize o dia.");
        assert!(matches!(
            update_instructions(dir.path(), &created.id, "   "),
            Err(BotError::InvalidInstructions)
        ));
    }

    #[test]
    fn a_bot_is_deleted_with_its_folder_and_an_unknown_one_is_refused() {
        let dir = tempfile::tempdir().expect("temp dir");
        let created = create(dir.path(), new_bot("Bento")).expect("create");

        delete(dir.path(), &created.id).expect("delete");

        assert!(!dir.path().join(&created.id).exists());
        assert!(matches!(
            delete(dir.path(), &created.id),
            Err(BotError::UnknownBot)
        ));
    }
}
