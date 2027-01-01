//! Moving a bot between machines. Each side answers [`MoveRequest`]s over its own bots folder and
//! database; [`transfer`] drives the two. The source keeps the bot, refused to every turn, until
//! the destination says it has a verified copy, and then archives its own instead of deleting it.

use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::bot_folder::{BotFolder, valid_id};
use crate::private_file;
use crate::storage::{Database, PackedChat};

/// What one request carries: small enough for every transport in between.
const CHUNK: usize = 1024 * 1024;
/// The whole bot, files and conversations.
const LIMIT: u64 = 200 * 1024 * 1024;
const MARKER: &str = "moving.json";
const ARRIVED: &str = "moved-in.json";
/// Never leaves the machine: MCP secrets, run files and the owner mark of triggers.
/// The old engine's threads stay too: they were copied into the conversations before the move.
const LEFT_BEHIND: [&str; 9] = [
    ".agents",
    ".codex-home",
    ".opencode-config",
    "mcp.json",
    "secrets.json",
    ".run",
    "bot-incarnation",
    "threads",
    "main-thread",
];

/// One change at a time, so a commit and a give up cannot cross.
static STEP: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(
    rename_all = "camelCase",
    tag = "step",
    rename_all_fields = "camelCase"
)]
pub enum MoveRequest {
    /// Source: where the bot is leaving for, if a move is under way. Answers [`Moving`] or null.
    State {
        id: String,
    },
    /// Source: marks the bot as leaving for `to` and packs it. Answers [`Packed`].
    Pack {
        id: String,
        to: String,
    },
    Read {
        transfer: String,
        offset: u64,
    },
    Write {
        transfer: String,
        offset: u64,
        data: String,
    },
    /// Destination: checks the copy and makes the bot exist. Safe to repeat.
    Commit {
        transfer: String,
        sha256: String,
    },
    /// Destination: the bot this transfer made, if it did.
    Received {
        transfer: String,
    },
    /// Destination: the bot it made, or else a promise that it never will.
    Settle {
        transfer: String,
    },
    /// Source: the destination has it. The copy here is kept aside.
    Archive {
        id: String,
        transfer: String,
    },
    /// Source: the destination never will have it.
    Cancel {
        id: String,
        transfer: String,
    },
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Packed {
    pub transfer: String,
    pub size: u64,
    pub sha256: String,
}

/// A bot marked as leaving: it answers nothing until the move is finished or given up.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Moving {
    pub transfer: String,
    pub to: String,
}

#[derive(Debug, thiserror::Error)]
pub enum MoveError {
    #[error("{0}")]
    Refused(&'static str),
    #[error("Could not read or write the bot: {0}")]
    Io(#[from] io::Error),
    #[error("Could not read or write the bot's conversations: {0}")]
    Database(#[from] crate::storage::DatabaseError),
    #[error("The bot's package is not valid: {0}")]
    Format(#[from] serde_json::Error),
}

#[derive(Deserialize, Serialize)]
struct Package {
    version: u8,
    bot: String,
    files: Vec<PackedFile>,
    chats: Vec<PackedChat>,
}

#[derive(Deserialize, Serialize)]
struct PackedFile {
    path: String,
    data: String,
    executable: bool,
}

pub fn moving(bot_dir: &Path) -> Option<Moving> {
    let bytes = fs::read(bot_dir.join(MARKER)).ok()?;
    // A marker that cannot be read still holds the bot.
    Some(serde_json::from_slice(&bytes).unwrap_or(Moving {
        transfer: String::new(),
        to: String::new(),
    }))
}

pub struct BotMoves<'a> {
    pub bots: &'a Path,
    pub database: &'a Database,
}

impl BotMoves<'_> {
    pub fn handle(&self, request: MoveRequest) -> Result<Value, MoveError> {
        let _step = STEP.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(match request {
            MoveRequest::State { id } => {
                let folder = BotFolder::existing(self.bots, &id)
                    .map_err(|_| MoveError::Refused("This bot is not here."))?;
                json!(moving(folder.dir()))
            }
            MoveRequest::Pack { id, .. } if super::lynx_bot::is_lynx(&id) => {
                return Err(MoveError::Refused("The Lynx bot stays on this computer."));
            }
            MoveRequest::Pack { id, to } => serde_json::to_value(self.pack(&id, &to)?)?,
            MoveRequest::Read { transfer, offset } => {
                let mut file = fs::File::open(self.file(&transfer, "out")?)?;
                file.seek(SeekFrom::Start(offset))?;
                let mut bytes = Vec::new();
                file.take(CHUNK as u64).read_to_end(&mut bytes)?;
                json!(STANDARD.encode(bytes))
            }
            MoveRequest::Write {
                transfer,
                offset,
                data,
            } => {
                self.write(&transfer, offset, &data)?;
                Value::Null
            }
            MoveRequest::Commit { transfer, sha256 } => json!(self.commit(&transfer, &sha256)?),
            MoveRequest::Received { transfer } => json!(self.received(&transfer)?),
            MoveRequest::Settle { transfer } => {
                let made = self.received(&transfer)?;
                if made.is_none() {
                    private_file::write(&self.file(&transfer, "refused")?, b"")?;
                    let _ = fs::remove_file(self.file(&transfer, "in")?);
                }
                json!(made)
            }
            MoveRequest::Archive { id, transfer } => {
                self.archive(&id, &transfer)?;
                Value::Null
            }
            MoveRequest::Cancel { id, transfer } => {
                let folder = BotFolder::existing(self.bots, &id)
                    .map_err(|_| MoveError::Refused("This bot is not here."))?;
                if moving(folder.dir()).is_some_and(|moving| moving.transfer == transfer) {
                    fs::remove_file(folder.dir().join(MARKER))?;
                    let _ = fs::remove_file(self.file(&transfer, "out")?);
                }
                Value::Null
            }
        })
    }

    fn beside(&self, name: &str) -> PathBuf {
        self.bots.with_file_name(name)
    }

    /// A transfer's file. The id is checked: it names files.
    fn file(&self, transfer: &str, kind: &str) -> Result<PathBuf, MoveError> {
        if transfer.len() != 32 || !transfer.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(MoveError::Refused("That is not a transfer."));
        }
        Ok(self
            .beside("bot-transfers")
            .join(format!("{transfer}.{kind}")))
    }

    /// The conversations that travel: not the channel sessions, nor the runs of triggers.
    fn conversations(&self, id: &str) -> Result<Vec<String>, MoveError> {
        let prefix = format!("bot:{id}:");
        let mut ids = self.database.chats_starting_with(&prefix)?;
        ids.retain(|chat| {
            let thread = &chat[prefix.len()..];
            !thread.starts_with("ch-") && !thread.starts_with("auto-")
        });
        Ok(ids)
    }

    fn pack(&self, id: &str, to: &str) -> Result<Packed, MoveError> {
        let folder = BotFolder::existing(self.bots, id)
            .map_err(|_| MoveError::Refused("This bot is not here."))?;
        let transfer = match moving(folder.dir()) {
            Some(held) if held.to == to => held.transfer,
            Some(_) => {
                return Err(MoveError::Refused(
                    "Finish or cancel the move already under way first.",
                ));
            }
            None => uuid::Uuid::new_v4().simple().to_string(),
        };
        let provider = folder.settings().ok().map(|settings| settings.provider);
        if provider.as_deref() != Some("claude") {
            return Err(MoveError::Refused("Only a Claude bot can be moved."));
        }
        let queued = self.database.queued_chat_messages()?;
        let conversations = self.conversations(id)?;
        if conversations.iter().any(|chat| queued.contains_key(chat)) {
            return Err(MoveError::Refused(
                "Messages are still waiting to be sent to this bot.",
            ));
        }
        let mut files = Vec::new();
        let mut size = 0;
        pack_folder(folder.dir(), folder.dir(), &mut files, &mut size)?;
        let mut chats = Vec::new();
        for chat in conversations {
            chats.extend(self.database.export_chat(&chat)?);
        }
        let package = serde_json::to_vec(&Package {
            version: 1,
            bot: id.to_owned(),
            files,
            chats,
        })?;
        if package.len() as u64 > LIMIT {
            return Err(MoveError::Refused(
                "The bot's folder and conversations are over 200 MB.",
            ));
        }
        private_file::write(&self.file(&transfer, "out")?, &package)?;
        // Marked last: a pack that fails leaves the bot as it was.
        let held = serde_json::to_vec(&Moving {
            transfer: transfer.clone(),
            to: to.to_owned(),
        })?;
        private_file::write(&folder.dir().join(MARKER), &held)?;
        Ok(Packed {
            transfer,
            size: package.len() as u64,
            sha256: digest(&package),
        })
    }

    fn write(&self, transfer: &str, offset: u64, data: &str) -> Result<(), MoveError> {
        if self.file(transfer, "refused")?.exists() {
            return Err(MoveError::Refused("This transfer was given up."));
        }
        let bytes = STANDARD
            .decode(data)
            .map_err(|_| MoveError::Refused("A piece of the bot did not arrive whole."))?;
        if bytes.len() > CHUNK || offset.saturating_add(bytes.len() as u64) > LIMIT {
            return Err(MoveError::Refused("The bot is too large to move."));
        }
        let path = self.file(transfer, "in")?;
        if offset == 0 {
            private_file::write(&path, &bytes)?;
            return Ok(());
        }
        let mut file = fs::File::options().write(true).open(path)?;
        file.seek(SeekFrom::Start(offset))?;
        file.write_all(&bytes)?;
        Ok(())
    }

    fn received(&self, transfer: &str) -> Result<Option<String>, MoveError> {
        if let Ok(bot) = fs::read_to_string(self.file(transfer, "received")?) {
            return Ok(Some(bot));
        }
        // The folder carries it too, for a stop between making the bot and writing the receipt.
        let Ok(bots) = fs::read_dir(self.bots) else {
            return Ok(None);
        };
        Ok(bots
            .flatten()
            .find(|bot| {
                fs::read_to_string(bot.path().join(ARRIVED)).is_ok_and(|held| held == transfer)
            })
            .map(|bot| bot.file_name().to_string_lossy().into_owned()))
    }

    fn commit(&self, transfer: &str, sha256: &str) -> Result<String, MoveError> {
        if let Some(bot) = self.received(transfer)? {
            return Ok(bot);
        }
        if self.file(transfer, "refused")?.exists() {
            return Err(MoveError::Refused("This transfer was given up."));
        }
        let bytes = fs::read(self.file(transfer, "in")?)?;
        if digest(&bytes) != sha256 {
            return Err(MoveError::Refused("The copy does not match the original."));
        }
        let package: Package = serde_json::from_slice(&bytes)?;
        let id = package.bot;
        let prefix = format!("bot:{id}:");
        if package.version != 1
            || !valid_id(&id)
            || !package
                .chats
                .iter()
                .all(|chat| chat.id.starts_with(&prefix))
        {
            return Err(MoveError::Refused("That bot's package is not valid."));
        }
        let destination = self.bots.join(&id);
        if destination.exists() {
            return Err(MoveError::Refused(
                "A bot with the same name already lives there.",
            ));
        }
        let staging = self.file(transfer, "folder")?;
        if staging.exists() {
            fs::remove_dir_all(&staging)?;
        }
        fs::create_dir_all(&staging)?;
        for file in &package.files {
            unpack_file(&staging, file)?;
        }
        private_file::write(&staging.join(ARRIVED), transfer.as_bytes())?;
        super::bot_execution_policy::initialize_new_bot(self.bots, &id)
            .map_err(io::Error::other)?;
        let worktree = destination.display().to_string();
        self.database.replace_chats(&worktree, &package.chats)?;
        // The bot exists from here on.
        fs::create_dir_all(self.bots)?;
        fs::rename(&staging, &destination)?;
        private_file::write(&self.file(transfer, "received")?, id.as_bytes())?;
        let _ = fs::remove_file(self.file(transfer, "in")?);
        Ok(id)
    }

    fn archive(&self, id: &str, transfer: &str) -> Result<(), MoveError> {
        let out = self.file(transfer, "out")?;
        if !valid_id(id) {
            return Err(MoveError::Refused("This bot is not here."));
        }
        let kept = self.beside("bots-moved").join(format!("{id}-{transfer}"));
        let folder = self.bots.join(id);
        if !kept.join("bot").exists() {
            if moving(&folder).is_none_or(|held| held.transfer != transfer) {
                return Err(MoveError::Refused("This bot is not leaving."));
            }
            fs::create_dir_all(&kept)?;
            fs::copy(&out, kept.join("conversations.json"))?;
            fs::rename(&folder, kept.join("bot"))?;
        }
        self.database.delete_chats(&self.conversations(id)?)?;
        let _ = fs::remove_file(out);
        Ok(())
    }
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Links are not followed: they stay with the archived copy.
fn pack_folder(
    root: &Path,
    dir: &Path,
    files: &mut Vec<PackedFile>,
    size: &mut u64,
) -> Result<(), MoveError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if LEFT_BEHIND.iter().any(|left| name == *left) || name == MARKER || name == ARRIVED {
            continue;
        }
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            pack_folder(root, &path, files, size)?;
        } else if kind.is_file() {
            *size += entry.metadata()?.len();
            if *size > LIMIT {
                return Err(MoveError::Refused("The bot's folder is over 200 MB."));
            }
            let relative: Option<Vec<&str>> = path
                .strip_prefix(root)
                .ok()
                .and_then(|path| path.iter().map(|part| part.to_str()).collect());
            let Some(relative) = relative else {
                return Err(MoveError::Refused(
                    "A file name in the bot's folder is not text.",
                ));
            };
            let mut bytes = fs::read(&path)?;
            if relative == ["bot.json"] {
                bytes = without_access(&bytes)?;
            }
            #[cfg(unix)]
            let executable = {
                use std::os::unix::fs::PermissionsExt;
                entry.metadata()?.permissions().mode() & 0o100 != 0
            };
            #[cfg(not(unix))]
            let executable = false;
            files.push(PackedFile {
                path: relative.join("/"),
                data: STANDARD.encode(bytes),
                executable,
            });
        }
    }
    Ok(())
}

/// Access to projects and commands was given on this machine and stays on it.
fn without_access(settings: &[u8]) -> Result<Vec<u8>, MoveError> {
    let mut value: Value = serde_json::from_slice(settings)?;
    if let Some(fields) = value.as_object_mut() {
        for key in [
            "projects",
            "repos",
            "workers",
            "commands",
            "defaultProjectId",
            "workspace",
        ] {
            fields.remove(key);
        }
    }
    Ok(serde_json::to_vec_pretty(&value)?)
}

fn unpack_file(staging: &Path, file: &PackedFile) -> Result<(), MoveError> {
    let relative = Path::new(&file.path);
    let plain = !file.path.is_empty()
        && relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
    if !plain {
        return Err(MoveError::Refused("That bot's package is not valid."));
    }
    let path = staging.join(relative);
    let data = STANDARD
        .decode(&file.data)
        .map_err(|_| MoveError::Refused("That bot's package is not valid."))?;
    private_file::write(&path, &data)?;
    #[cfg(unix)]
    if file.executable {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// One side of a move.
pub type Side<'a> = dyn FnMut(MoveRequest) -> Result<Value, String> + 'a;

fn read<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|error| error.to_string())
}

/// Moves the bot `id` from `source` to `destination`, named `to`, and returns its id there.
/// Repeating it after any failure finishes the same move.
pub fn transfer(
    source: &mut Side,
    destination: &mut Side,
    id: &str,
    to: &str,
) -> Result<String, String> {
    let packed: Packed = read(source(MoveRequest::Pack {
        id: id.to_owned(),
        to: to.to_owned(),
    })?)?;
    let transfer = packed.transfer.clone();
    let copied = copy(source, destination, &packed);
    let made = match copied {
        Ok(made) => made,
        Err(reason) => {
            // Only the destination can say the copy is not there; unsure, the bot stays held.
            let settled = destination(MoveRequest::Settle {
                transfer: transfer.clone(),
            });
            match settled.and_then(read::<Option<String>>) {
                Ok(Some(made)) => made,
                Ok(None) => {
                    source(MoveRequest::Cancel {
                        id: id.to_owned(),
                        transfer,
                    })?;
                    return Err(reason);
                }
                Err(_) => {
                    return Err(format!(
                        "{reason} The bot stays paused until you move it again or cancel."
                    ));
                }
            }
        }
    };
    source(MoveRequest::Archive {
        id: id.to_owned(),
        transfer,
    })?;
    Ok(made)
}

fn copy(source: &mut Side, destination: &mut Side, packed: &Packed) -> Result<String, String> {
    let transfer = &packed.transfer;
    let received = destination(MoveRequest::Received {
        transfer: transfer.clone(),
    })?;
    if let Some(made) = read::<Option<String>>(received)? {
        return Ok(made);
    }
    let mut offset = 0;
    while offset < packed.size {
        let data: String = read(source(MoveRequest::Read {
            transfer: transfer.clone(),
            offset,
        })?)?;
        let length = STANDARD
            .decode(&data)
            .map_err(|error| error.to_string())?
            .len() as u64;
        if length == 0 {
            return Err("The bot's package was cut short.".to_owned());
        }
        destination(MoveRequest::Write {
            transfer: transfer.clone(),
            offset,
            data,
        })?;
        offset += length;
    }
    read(destination(MoveRequest::Commit {
        transfer: transfer.clone(),
        sha256: packed.sha256.clone(),
    })?)
}

/// Gives up a move under way to `destination`. When the copy is already there the move is finished
/// instead, and true says so.
pub fn give_up(
    source: &mut Side,
    destination: &mut Side,
    id: &str,
    transfer: &str,
) -> Result<bool, String> {
    let made: Option<String> = read(destination(MoveRequest::Settle {
        transfer: transfer.to_owned(),
    })?)?;
    let id = id.to_owned();
    let transfer = transfer.to_owned();
    if made.is_some() {
        source(MoveRequest::Archive { id, transfer })?;
        Ok(true)
    } else {
        source(MoveRequest::Cancel { id, transfer })?;
        Ok(false)
    }
}

#[cfg(test)]
#[path = "bot_move_tests.rs"]
mod tests;
