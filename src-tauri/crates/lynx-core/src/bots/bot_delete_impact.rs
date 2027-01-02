//! What deleting a bot takes with it, read before the owner confirms: the team members the removal drops and
//! the workers it stops. Nothing here changes anything.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::orchestration::service::Orchestration;
use crate::team::team_service::TeamService;

/// What deleting a bot takes with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DeleteImpact {
    /// The bot's members in every team, then the members under them, as the removal takes them.
    pub members: Vec<ImpactMember>,
    /// The workers the bot started that still run; deleting the bot stops them.
    pub running_workers: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ImpactMember {
    pub role: String,
    /// How many members sit directly under this one.
    pub under: u32,
}

/// What deleting `bot` takes with it. Workers are counted the way the deletion stops them.
pub fn delete_impact(
    team: &TeamService,
    orchestration: &Orchestration,
    bot: &str,
) -> Result<DeleteImpact, String> {
    let members = team.bot_members(bot).map_err(|error| error.to_string())?;
    let listed = members
        .iter()
        .map(|member| ImpactMember {
            role: member.role.clone(),
            under: count(
                members
                    .iter()
                    .filter(|other| other.parent_id.as_deref() == Some(member.id.as_str()))
                    .count(),
            ),
        })
        .collect();
    let running = orchestration
        .workers_of_bot(bot)
        .map_err(|error| error.to_string())?
        .iter()
        .filter(|worker| worker.running)
        .count();
    Ok(DeleteImpact {
        members: listed,
        running_workers: count(running),
    })
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
