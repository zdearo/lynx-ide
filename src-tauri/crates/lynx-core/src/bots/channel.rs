//! A channel: a shared conversation between the person and a few bots. It lives in its own folder,
//! `LYNX_HOME/channels/<id>/`, with `channel.json` (its name and members) and the `conversation.json`
//! every chat keeps. Channels sit outside teams: a channel names its members, not a team.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;

use super::bot_folder::{self, BotError};
use crate::private_file;

const SETTINGS_FILE: &str = "channel.json";
const MAX_NAME: usize = 40;
/// The private conversation of two bots is a channel nobody lists. No name slugs into a ".".
const PAIR: &str = "dm.";
/// What a host puts before the id of a channel the desktop keeps, in the session of its member there.
pub const DESK: &str = "desk.";

/// A member of a pair as its id writes it: a bot of another machine is `<bot>@<host>` everywhere
/// else, and `<bot>+<host>` here, since an `@` in a channel's id says which host keeps it.
fn pair_part(bot: &str) -> String {
    bot.replace('@', "+")
}

/// The id of the private conversation of two bots, the same from either side.
pub fn pair_id(a: &str, b: &str) -> String {
    let (a, b) = (pair_part(a), pair_part(b));
    let (first, second) = if a < b { (a, b) } else { (b, a) };
    format!("{PAIR}{first}.{second}")
}

/// The two bots of a private conversation; none for a channel's id.
pub fn pair_members(id: &str) -> Option<(String, String)> {
    let (a, b) = id.strip_prefix(PAIR)?.split_once('.')?;
    let member = |part: &str| {
        let valid = match part.split_once('+') {
            Some((bot, host)) => bot_folder::valid_id(bot) && bot_folder::valid_id(host),
            None => bot_folder::valid_id(part),
        };
        valid.then(|| part.replace('+', "@"))
    };
    Some((member(a)?, member(b)?))
}

/// Makes the folder of two bots' private conversation, the first time one writes to the other.
pub fn open_pair(channels_dir: &Path, a: &str, b: &str) -> Result<String, BotError> {
    let id = pair_id(a, b);
    let dir = channels_dir.join(&id);
    if !dir.join(SETTINGS_FILE).is_file() {
        fs::create_dir_all(&dir)?;
        write_settings(
            &dir,
            &ChannelSettings {
                name: id.clone(),
                members: vec![a.to_owned(), b.to_owned()],
            },
        )?;
    }
    Ok(id)
}

/// The private conversations that exist, of every pair.
pub fn pairs(channels_dir: &Path) -> Vec<String> {
    let entries = fs::read_dir(channels_dir).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|id| pair_members(id).is_some())
        .collect()
}

/// What `channel.json` says. A file that lacks a field gets the default for it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChannelSettings {
    pub name: String,
    pub members: Vec<String>,
}

/// A channel as the sidebar lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ChannelSummary {
    pub id: String,
    pub name: String,
    pub members: Vec<String>,
}

/// What the form asks for when a channel is made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct NewChannel {
    pub name: String,
    pub members: Vec<String>,
}

/// Every channel in `channels_dir`, by name. A folder whose settings cannot be read is left out.
pub fn list(channels_dir: &Path) -> Result<Vec<ChannelSummary>, BotError> {
    let entries = match fs::read_dir(channels_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut channels = Vec::new();
    for entry in entries {
        let dir = entry?.path();
        let Some(id) = dir
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_owned)
        else {
            continue;
        };
        if pair_members(&id).is_some() {
            continue;
        }
        match read_settings(&dir) {
            Ok(settings) => channels.push(summary(id, settings)),
            Err(BotError::Io(error)) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => log::warn!("channel {id} is left out of the list: {error}"),
        }
    }
    channels.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    Ok(channels)
}

/// Makes a channel's folder. Its members must be bots that exist, each named once.
pub fn create(
    channels_dir: &Path,
    is_bot: &dyn Fn(&str) -> bool,
    channel: NewChannel,
) -> Result<ChannelSummary, BotError> {
    let name = channel.name.trim().to_owned();
    if name.is_empty()
        || name.chars().count() > MAX_NAME
        || !name.chars().any(char::is_alphanumeric)
    {
        return Err(BotError::InvalidChannel);
    }
    let id = bot_folder::slug(&name);
    if id.is_empty() {
        return Err(BotError::InvalidChannel);
    }
    let members = checked_members(is_bot, channel.members)?;
    let dir = channels_dir.join(&id);
    if dir.exists() {
        return Err(BotError::ChannelExists);
    }
    fs::create_dir_all(&dir)?;
    write_settings(
        &dir,
        &ChannelSettings {
            name: name.clone(),
            members: members.clone(),
        },
    )?;
    Ok(ChannelSummary { id, name, members })
}

/// Makes a channel again under the id it had on another machine.
pub fn restore(
    channels_dir: &Path,
    bots_dir: &Path,
    id: &str,
    channel: NewChannel,
) -> Result<(), BotError> {
    let settings = ChannelSettings {
        name: channel.name,
        members: checked_members(
            &|bot| bot_folder::folder_of(bots_dir, bot).is_ok(),
            channel.members,
        )?,
    };
    if !bot_folder::valid_id(id) {
        return Err(BotError::InvalidChannel);
    }
    let dir = channels_dir.join(id);
    fs::create_dir_all(&dir)?;
    write_settings(&dir, &settings)
}

/// Replaces a channel's members. Its name and conversation stay as they are.
pub fn update_members(
    channels_dir: &Path,
    is_bot: &dyn Fn(&str) -> bool,
    id: &str,
    members: Vec<String>,
) -> Result<ChannelSummary, BotError> {
    let (dir, settings) = open(channels_dir, id)?;
    let settings = ChannelSettings {
        members: checked_members(is_bot, members)?,
        ..settings
    };
    write_settings(&dir, &settings)?;
    Ok(summary(id.to_owned(), settings))
}

/// Removes a channel's folder, with its settings and conversation. The bots in it stay as they are.
pub fn delete(channels_dir: &Path, id: &str) -> Result<(), BotError> {
    let (dir, _) = open(channels_dir, id)?;
    fs::remove_dir_all(dir)?;
    Ok(())
}

/// The members a channel names: each one a bot that exists, once.
fn checked_members(
    is_bot: &dyn Fn(&str) -> bool,
    members: Vec<String>,
) -> Result<Vec<String>, BotError> {
    let mut checked: Vec<String> = Vec::new();
    for member in members {
        if !is_bot(&member) {
            return Err(BotError::UnknownBot);
        }
        if !checked.contains(&member) {
            checked.push(member);
        }
    }
    Ok(checked)
}

fn write_settings(dir: &Path, settings: &ChannelSettings) -> Result<(), BotError> {
    let text = serde_json::to_string_pretty(settings).map_err(io::Error::other)?;
    private_file::write(&dir.join(SETTINGS_FILE), text.as_bytes())?;
    Ok(())
}

/// A channel's folder and settings, for a channel that exists.
pub fn open(channels_dir: &Path, id: &str) -> Result<(PathBuf, ChannelSettings), BotError> {
    if !bot_folder::valid_id(id) && pair_members(id).is_none() {
        return Err(BotError::UnknownChannel);
    }
    let dir = channels_dir.join(id);
    if !dir.join(SETTINGS_FILE).is_file() {
        return Err(BotError::UnknownChannel);
    }
    let settings = read_settings(&dir)?;
    Ok((dir, settings))
}

fn read_settings(dir: &Path) -> Result<ChannelSettings, BotError> {
    let text = fs::read_to_string(dir.join(SETTINGS_FILE))?;
    Ok(serde_json::from_str(&text).map_err(io::Error::other)?)
}

fn summary(id: String, settings: ChannelSettings) -> ChannelSummary {
    ChannelSummary {
        id,
        name: settings.name,
        members: settings.members,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::bot_folder::{NewBot, create as create_bot};

    fn is_bot(dir: &Path) -> impl Fn(&str) -> bool + '_ {
        |bot| bot_folder::BotFolder::existing(dir, bot).is_ok()
    }

    #[test]
    fn a_pair_across_machines_names_its_members_without_an_at() {
        let id = pair_id("ada", "bento@h-1");
        assert_eq!(id, "dm.ada.bento+h-1");
        assert_eq!(id, pair_id("bento@h-1", "ada"));
        let members = pair_members(&id).expect("a pair");
        assert_eq!(members, ("ada".to_owned(), "bento@h-1".to_owned()));
        assert!(pair_members("dm.ada.../x").is_none());
    }

    fn bot(dir: &Path, name: &str) -> String {
        create_bot(
            dir,
            NewBot {
                name: name.to_owned(),
                color: "sky".to_owned(),
                face: None,
                provider: "claude".to_owned(),
                model: None,
                instructions: "Ajude.".to_owned(),
                team: None,
            },
        )
        .expect("the bot is made")
        .id
    }

    #[test]
    fn a_channel_is_listed_with_its_members_once_each() {
        let root = tempfile::tempdir().expect("temp dir");
        let (bots, channels) = (root.path().join("bots"), root.path().join("channels"));
        let ada = bot(&bots, "Ada");

        let made = create(
            &channels,
            &is_bot(&bots),
            NewChannel {
                name: " Engenharia ".to_owned(),
                members: vec![ada.clone(), ada.clone()],
            },
        )
        .expect("create");

        assert_eq!(made.id, "engenharia");
        assert_eq!(made.name, "Engenharia");
        assert_eq!(made.members, vec![ada]);
        assert_eq!(list(&channels).expect("list"), vec![made]);
    }

    #[test]
    fn the_members_change_and_the_name_stays() {
        let root = tempfile::tempdir().expect("temp dir");
        let (bots, channels) = (root.path().join("bots"), root.path().join("channels"));
        let ada = bot(&bots, "Ada");
        let bento = bot(&bots, "Bento");
        create(
            &channels,
            &is_bot(&bots),
            NewChannel {
                name: "Infra".to_owned(),
                members: vec![ada.clone()],
            },
        )
        .expect("create");

        let updated = update_members(
            &channels,
            &is_bot(&bots),
            "infra",
            vec![bento.clone(), bento.clone()],
        )
        .expect("update");

        assert_eq!(updated.name, "Infra");
        assert_eq!(updated.members, vec![bento]);
        assert!(matches!(
            update_members(
                &channels,
                &is_bot(&bots),
                "infra",
                vec!["ninguem".to_owned()]
            ),
            Err(BotError::UnknownBot)
        ));
    }

    #[test]
    fn a_deleted_channel_goes_with_its_folder_and_its_bots_stay() {
        let root = tempfile::tempdir().expect("temp dir");
        let (bots, channels) = (root.path().join("bots"), root.path().join("channels"));
        let ada = bot(&bots, "Ada");
        create(
            &channels,
            &is_bot(&bots),
            NewChannel {
                name: "Infra".to_owned(),
                members: vec![ada.clone()],
            },
        )
        .expect("create");

        delete(&channels, "infra").expect("delete");

        assert!(list(&channels).expect("list").is_empty());
        assert!(!channels.join("infra").exists());
        assert!(bot_folder::detail(&bots, &ada).is_ok());
        assert!(matches!(
            delete(&channels, "infra"),
            Err(BotError::UnknownChannel)
        ));
    }

    #[test]
    fn a_member_that_is_not_a_bot_or_a_repeated_name_is_refused() {
        let root = tempfile::tempdir().expect("temp dir");
        let (bots, channels) = (root.path().join("bots"), root.path().join("channels"));
        bot(&bots, "Ada");
        let new = |name: &str, member: &str| NewChannel {
            name: name.to_owned(),
            members: vec![member.to_owned()],
        };

        assert!(matches!(
            create(&channels, &is_bot(&bots), new("Infra", "ninguem")),
            Err(BotError::UnknownBot)
        ));
        create(&channels, &is_bot(&bots), new("Infra", "ada")).expect("first");
        assert!(matches!(
            create(&channels, &is_bot(&bots), new("infra", "ada")),
            Err(BotError::ChannelExists)
        ));
        assert!(matches!(
            open(&channels, "nao-existe"),
            Err(BotError::UnknownChannel)
        ));
    }
}
