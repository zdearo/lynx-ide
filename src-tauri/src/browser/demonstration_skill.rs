//! Saves a reviewed browser script as a skill of a bot, through the bots' skill service: the same
//! checks a folder the person picks gets, and the same copy. Nothing is saved unless the person asks
//! for it, and the bot must exist in the bots folder. A tab of a bot keeps its skills with that bot;
//! a tab of a worktree keeps them with the bot the person chooses.

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use super::page_owner::PageOwner;
use crate::bots::bot_folder::{BotError, folder_of};
use crate::bots::bot_skills::{self, BotSkill, valid_name};

const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_DESCRIPTION_CHARS: usize = 1024;
/// Where a draft is written before the skill service copies it. Under the bots folder, and named
/// with a dot, so the bot listing never takes it for a bot.
const DRAFTS_DIR: &str = ".skill-drafts";

/// What the person chose to keep: the skill's name, what it is for, and the reviewed Markdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillRequest {
    pub name: String,
    pub description: String,
    pub body: String,
}

#[derive(Debug, thiserror::Error)]
pub enum SkillSaveError {
    #[error("choose the bot that keeps this skill")]
    NoBotChosen,
    #[error("this tab belongs to another bot, so its skill goes to that bot")]
    OtherBotTab,
    #[error("a personal browser tab is private and its steps cannot be saved to a bot")]
    PersonalTab,
    #[error("a skill name is lowercase letters, digits and hyphens, up to 64 characters")]
    InvalidName,
    #[error("a skill needs a description of 1 to 1024 characters")]
    InvalidDescription,
    #[error("the steps are empty or longer than 64 KB")]
    InvalidBody,
    #[error(transparent)]
    Bot(#[from] BotError),
    #[error("the skill draft could not be written: {0}")]
    Io(#[from] std::io::Error),
}

/// The bot a skill goes to. A tab of a bot keeps its skills with that bot, and a choice of another bot
/// is refused. A tab of a worktree needs the person to choose the bot.
pub fn skill_target(owner: &PageOwner, chosen: Option<&str>) -> Result<String, SkillSaveError> {
    match (owner, chosen) {
        (PageOwner::Bot { id }, Some(chosen)) if chosen != id => Err(SkillSaveError::OtherBotTab),
        (PageOwner::Bot { id }, _) => Ok(id.clone()),
        (PageOwner::Workspace { .. }, Some(chosen)) => Ok(chosen.to_owned()),
        (PageOwner::Workspace { .. }, None) => Err(SkillSaveError::NoBotChosen),
        (PageOwner::Personal, _) => Err(SkillSaveError::PersonalTab),
    }
}

/// Saves the request as a skill of the bot `bot_id`. Returns the bot's skills after the copy. A skill
/// already under that name is refused by the skill service, never overwritten.
pub fn save_as_skill(
    bots_dir: &Path,
    bot_id: &str,
    request: &SkillRequest,
) -> Result<Vec<BotSkill>, SkillSaveError> {
    // Checks the id and that the bot exists; never makes a folder for it.
    let bot_dir = folder_of(bots_dir, bot_id)?;
    if !valid_name(&request.name) {
        return Err(SkillSaveError::InvalidName);
    }
    let description = request.description.trim();
    if description.is_empty() || description.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(SkillSaveError::InvalidDescription);
    }
    if request.body.trim().is_empty() || request.body.len() > MAX_BODY_BYTES {
        return Err(SkillSaveError::InvalidBody);
    }

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let draft = bots_dir.join(DRAFTS_DIR).join(format!("{bot_id}-{stamp}"));
    fs::create_dir_all(&draft)?;
    let result = match fs::write(draft.join("SKILL.md"), skill_text(request, description)) {
        Ok(()) => bot_skills::add(&bot_dir, &draft).map_err(SkillSaveError::from),
        Err(error) => Err(SkillSaveError::from(error)),
    };
    let _ = fs::remove_dir_all(&draft);
    result
}

/// The skill file the bot reads: the name and description, then the body. The description is a
/// JSON string, which is also a valid YAML string, so any text survives the front matter.
fn skill_text(request: &SkillRequest, description: &str) -> String {
    let description = Value::String(description.to_owned());
    format!(
        "---\nname: {}\ndescription: {description}\n---\n{}",
        request.name, request.body
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::bot_folder::BotFolder;

    fn request(name: &str) -> SkillRequest {
        SkillRequest {
            name: name.to_owned(),
            description: "Opens the dashboard the person uses".to_owned(),
            body: "# Browser steps\n\n1. Open example.com\n2. Click the link \"Dashboard\"\n"
                .to_owned(),
        }
    }

    fn bots(dir: &tempfile::TempDir) -> std::path::PathBuf {
        let bots = dir.path().join("bots");
        BotFolder::open(&bots, "ada").expect("the bot exists");
        bots
    }

    #[test]
    fn the_reviewed_script_becomes_a_skill_of_the_chosen_bot() {
        let dir = tempfile::tempdir().unwrap();
        let bots = bots(&dir);

        let skills = save_as_skill(&bots, "ada", &request("open-dashboard")).unwrap();

        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "open-dashboard");
        assert_eq!(skills[0].description, "Opens the dashboard the person uses");
        let text =
            fs::read_to_string(bots.join("ada/.claude/skills/open-dashboard/SKILL.md")).unwrap();
        assert!(text.contains("1. Open example.com"), "{text}");
        assert!(
            fs::read_dir(bots.join(DRAFTS_DIR))
                .unwrap()
                .next()
                .is_none(),
            "the draft is removed once copied"
        );
    }

    #[test]
    fn a_skill_already_under_that_name_is_refused_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let bots = bots(&dir);
        save_as_skill(&bots, "ada", &request("open-dashboard")).unwrap();

        let mut again = request("open-dashboard");
        again.body = "replaced".to_owned();
        let error = save_as_skill(&bots, "ada", &again).unwrap_err();

        assert!(
            matches!(error, SkillSaveError::Bot(BotError::SkillExists)),
            "{error}"
        );
        let text =
            fs::read_to_string(bots.join("ada/.claude/skills/open-dashboard/SKILL.md")).unwrap();
        assert!(!text.contains("replaced"), "{text}");
    }

    #[test]
    fn a_bot_tab_keeps_its_skill_and_a_worktree_tab_must_choose_a_bot() {
        let bot_tab = PageOwner::Bot {
            id: "ada".to_owned(),
        };
        assert_eq!(skill_target(&bot_tab, None).unwrap(), "ada");
        assert_eq!(skill_target(&bot_tab, Some("ada")).unwrap(), "ada");
        assert!(matches!(
            skill_target(&bot_tab, Some("grace")),
            Err(SkillSaveError::OtherBotTab)
        ));

        let worktree = PageOwner::Workspace {
            worktree_path: "/work/a".to_owned(),
        };
        assert!(matches!(
            skill_target(&worktree, None),
            Err(SkillSaveError::NoBotChosen)
        ));
        assert_eq!(skill_target(&worktree, Some("ada")).unwrap(), "ada");
    }

    #[test]
    fn a_name_that_is_not_a_plain_slug_is_refused_before_anything_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let bots = bots(&dir);
        for name in ["../escape", "Open Dashboard", "", "x/y"] {
            let error = save_as_skill(&bots, "ada", &request(name)).unwrap_err();
            assert!(
                matches!(error, SkillSaveError::InvalidName),
                "{name:?}: {error}"
            );
        }
        assert!(!bots.join(DRAFTS_DIR).exists(), "nothing was drafted");
    }

    #[test]
    fn a_bot_that_is_not_a_folder_of_the_bots_is_refused_and_nothing_is_made() {
        let dir = tempfile::tempdir().unwrap();
        let bots = bots(&dir);
        for id in ["../ada", "missing", "Ada"] {
            let error = save_as_skill(&bots, id, &request("open-dashboard")).unwrap_err();
            assert!(
                matches!(error, SkillSaveError::Bot(BotError::UnknownBot)),
                "{id:?}: {error}"
            );
        }
        assert!(
            !bots.join(DRAFTS_DIR).exists(),
            "no draft folder for an unknown bot"
        );
    }

    #[test]
    fn an_empty_description_or_an_empty_script_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let bots = bots(&dir);
        let mut no_description = request("open-dashboard");
        no_description.description = "   ".to_owned();
        assert!(matches!(
            save_as_skill(&bots, "ada", &no_description),
            Err(SkillSaveError::InvalidDescription)
        ));
        let mut no_steps = request("open-dashboard");
        no_steps.body = "\n".to_owned();
        assert!(matches!(
            save_as_skill(&bots, "ada", &no_steps),
            Err(SkillSaveError::InvalidBody)
        ));
    }
}
