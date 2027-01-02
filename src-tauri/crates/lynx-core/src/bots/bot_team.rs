//! The bot's own member in the team of a worktree, which is what lets it coordinate workers there.

use std::path::Path;

use super::bot_folder::{self, BotError};
use crate::team::team_model::NewTeamMember;
use crate::team::team_service::TeamService;

/// Used only for an exact, already-authorized registered checkout.
pub fn ensure_bot_worktree_team(
    bots_dir: &Path,
    team: &TeamService,
    bot: &str,
    worktree: &str,
) -> Result<(), BotError> {
    prepare_bot_worktree_team(bots_dir, team, bot, worktree).map(|_| ())
}

/// Prepare the coordinator in the exact Team, returning its ID only if this call created it.
pub fn prepare_bot_worktree_team(
    bots_dir: &Path,
    team: &TeamService,
    bot: &str,
    worktree: &str,
) -> Result<Option<String>, BotError> {
    if team
        .members()
        .map_err(|error| BotError::ProjectTeam(error.to_string()))?
        .iter()
        .any(|member| member.bot_id.as_deref() == Some(bot) && member.worktree == worktree)
    {
        return Ok(None);
    }
    // A bot of a host (`<bot>@<host>`) has no folder here: it goes by its id.
    let role = match bot.split_once('@') {
        Some((name, _)) => name.to_owned(),
        None => bot_folder::detail(bots_dir, bot)?.name,
    };
    match team.add_member(NewTeamMember::Bot {
        bot_id: bot.to_owned(),
        role,
        worktree: worktree.to_owned(),
    }) {
        Ok(member) => Ok(Some(member.id)),
        Err(error)
            if team.members().is_ok_and(|members| {
                members.iter().any(|member| {
                    member.bot_id.as_deref() == Some(bot) && member.worktree == worktree
                })
            }) =>
        {
            let _ = error;
            Ok(None)
        }
        Err(error) => Err(BotError::ProjectTeam(error.to_string())),
    }
}
