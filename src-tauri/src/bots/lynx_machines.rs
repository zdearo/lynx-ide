//! How the Lynx bot of this computer reaches the bots that live on SSH hosts.

use std::path::Path;
use std::sync::Arc;

use lynx_core::bots::bot_skills::{self, BotSkillPreview};
use lynx_server::bot_rpc::{BotRequest, ManageRequest};
use serde_json::{Value, json};
use tauri::{AppHandle, Manager};

use super::bot_folder::{BotDetail, BotSummary, NewBot};
use super::channel::NewChannel;
use super::{host_bots, host_channels};
use crate::remote::RemoteState;

/// Bots of other machines are named `<bot>@<host>`.
pub trait Machines: Send + Sync {
    /// The SSH hosts and the bots known on them.
    fn list(&self) -> Value;
    fn create(&self, machine: &str, bot: NewBot) -> Result<BotSummary, String>;
    /// None when every member is of this computer.
    fn create_channel(&self, channel: &NewChannel) -> Result<Option<String>, String>;
    fn detail(&self, bot: &str) -> Result<BotDetail, String>;
    fn manage(&self, bot: &str, request: ManageRequest) -> Result<Value, String>;
}

/// Reviews a skill folder of this computer and installs it on the host of `bot`.
pub fn install_skill(machines: &dyn Machines, bot: &str, source: &Path) -> Result<(), String> {
    let text = |error: super::bot_folder::BotError| error.to_string();
    let BotSkillPreview { name, digest, .. } = bot_skills::preview(source).map_err(text)?;
    let package = bot_skills::pack(source).map_err(text)?;
    machines
        .manage(
            bot,
            ManageRequest::SkillInstall {
                package,
                name,
                digest,
            },
        )
        .map(drop)
}

pub struct AppMachines(pub AppHandle);

impl Machines for AppMachines {
    fn list(&self) -> Value {
        let remote = self.0.state::<Arc<RemoteState>>();
        let bots = host_bots::summaries(&self.0);
        let mut machines: Vec<Value> = Vec::new();
        for (host, label) in remote.host_labels() {
            machines.push(json!({ "id": host, "name": label }));
        }
        json!({
            "machines": machines,
            "bots": bots
                .into_iter()
                .map(|bot| json!({ "id": bot.id, "name": bot.name, "machine": bot.team }))
                .collect::<Vec<_>>(),
        })
    }

    fn create(&self, machine: &str, bot: NewBot) -> Result<BotSummary, String> {
        let host = self
            .0
            .state::<Arc<RemoteState>>()
            .host_labels()
            .into_iter()
            .find(|(id, label)| id == machine || label.eq_ignore_ascii_case(machine))
            .map(|(id, _)| id)
            .ok_or("Não há máquina com esse nome ou id. Use bot_inspect sem bot para ver.")?;
        host_bots::create(&self.0, &host, bot).map_err(|error| error.to_string())
    }

    fn create_channel(&self, channel: &NewChannel) -> Result<Option<String>, String> {
        host_channels::create(&self.0, channel)
            .map(|made| made.map(|made| made.name))
            .map_err(|error| error.to_string())
    }

    fn detail(&self, bot: &str) -> Result<BotDetail, String> {
        let (bot, host) = host_bots::split(bot).ok_or("Use o id <bot>@<máquina>.")?;
        host_bots::detail(&self.0, host, bot).map_err(|error| error.to_string())
    }

    fn manage(&self, bot: &str, request: ManageRequest) -> Result<Value, String> {
        let (bot, host) = host_bots::split(bot).ok_or("Use o id <bot>@<máquina>.")?;
        let request = BotRequest::Manage {
            id: bot.to_owned(),
            request,
        };
        host_bots::call(&self.0, host, request).map_err(|error| error.to_string())
    }
}
