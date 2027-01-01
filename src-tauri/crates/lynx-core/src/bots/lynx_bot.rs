//! The bot that comes with Lynx. The app owns its name, face, instructions and skills; the person
//! only turns it off and picks its model.

use std::path::Path;
use std::{fs, io};

use super::bot_folder::{self, BotFace, BotSettings};
use crate::private_file;

/// Reserved: no bot the person makes gets this folder.
pub const ID: &str = "lynx-builtin";
pub const NAME: &str = "Lynx";
pub const INSTRUCTIONS: &str = include_str!("lynx_bot/instructions.md");

macro_rules! skill {
    ($name:literal) => {
        (
            $name,
            include_str!(concat!("lynx_bot/", $name, "/SKILL.md")),
        )
    };
}

const SKILLS: [(&str, &str); 6] = [
    skill!("automating"),
    skill!("configuring-lynx"),
    skill!("creating-bots"),
    skill!("designing-avatars"),
    skill!("using-lynx"),
    skill!("writing-skills"),
];

pub fn is_lynx(id: &str) -> bool {
    id == ID
}

pub fn face() -> BotFace {
    BotFace {
        shape: Some("lynx".to_owned()),
        color: Some("orange".to_owned()),
        ..BotFace::default()
    }
}

/// Makes the bot's folder when it is missing, and keeps its instructions those of this build.
pub fn ensure(bots_dir: &Path) -> io::Result<()> {
    let dir = bots_dir.join(ID);
    let settings = dir.join(bot_folder::SETTINGS_FILE);
    if !settings.is_file() {
        fs::create_dir_all(&dir)?;
        super::bot_execution_policy::initialize_new_bot(bots_dir, ID).map_err(io::Error::other)?;
        let mut first = BotSettings::default();
        first.name = NAME.to_owned();
        first.color = "amber".to_owned();
        let text = serde_json::to_string_pretty(&first).map_err(io::Error::other)?;
        private_file::write(&settings, text.as_bytes())?;
    }
    let instructions = dir.join(bot_folder::INSTRUCTIONS_FILE);
    if fs::read_to_string(&instructions).ok().as_deref() != Some(INSTRUCTIONS) {
        private_file::write(&instructions, INSTRUCTIONS.as_bytes())?;
    }
    Ok(())
}

/// Writes the skills of this build over the last ones; skills the person added stay.
pub fn install_skills(bot_dir: &Path) -> io::Result<()> {
    let turned_off = bot_dir.join(".claude").join("inactive-skills");
    for (name, text) in SKILLS {
        if turned_off.join(name).exists() {
            continue;
        }
        let dir = bot_dir.join(".claude").join("skills").join(name);
        fs::create_dir_all(&dir)?;
        private_file::write(&dir.join("SKILL.md"), text.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::bot_folder::{BotError, BotProfile, BotSetup, NewBot};
    use super::*;

    fn setup(provider: &str, team: Option<&str>) -> BotSetup {
        BotSetup {
            provider: provider.to_owned(),
            model: Some("opus".to_owned()),
            team: team.map(str::to_owned),
        }
    }

    #[test]
    fn the_app_owns_the_bot_and_the_person_only_picks_its_model() {
        let folder = tempfile::tempdir().expect("folder");
        let bots = folder.path();
        ensure(bots).expect("made");
        let listed = bot_folder::list(bots).expect("list");
        assert!(listed[0].builtin && listed[0].face == Some(face()));

        let profile = BotProfile {
            name: "Other".to_owned(),
            title: None,
            face: None,
        };
        for refused in [
            bot_folder::delete(bots, ID),
            bot_folder::update_instructions(bots, ID, "Be else.").map(drop),
            bot_folder::update_profile(bots, ID, profile).map(drop),
            bot_folder::update_setup(bots, ID, setup("chatgpt", None)).map(drop),
            bot_folder::update_setup(bots, ID, setup("claude", Some("A"))).map(drop),
        ] {
            assert!(matches!(refused, Err(BotError::BuiltIn)), "{refused:?}");
        }
        let changed = bot_folder::update_setup(bots, ID, setup("claude", None)).expect("model");
        assert_eq!(changed.model.as_deref(), Some("opus"));

        // A new build's text replaces the old one, and the chosen model stays.
        fs::write(bots.join(ID).join("INSTRUCTIONS.md"), "old").expect("write");
        ensure(bots).expect("again");
        let detail = bot_folder::detail(bots, ID).expect("detail");
        assert_eq!(detail.instructions, INSTRUCTIONS);
        assert_eq!(detail.model.as_deref(), Some("opus"));

        let other = bot_folder::create(
            bots,
            NewBot {
                name: "Lynx builtin".to_owned(),
                color: "sky".to_owned(),
                face: None,
                provider: "claude".to_owned(),
                model: None,
                instructions: "Hi.".to_owned(),
                team: None,
            },
        )
        .expect("another");
        assert!(other.id != ID && !other.builtin);
    }

    #[test]
    fn each_skill_declares_its_folder_name_and_when_to_use_it() {
        let folder = tempfile::tempdir().expect("folder");
        install_skills(folder.path()).expect("skills");
        for (name, text) in SKILLS {
            assert!(text.starts_with(&format!("---\nname: {name}\n")), "{name}");
            assert!(text.contains("Use when"), "{name}");
        }
    }
}
