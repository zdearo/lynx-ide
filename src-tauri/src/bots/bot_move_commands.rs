//! Moving a bot between this computer and the SSH hosts. The app carries the pieces; each side keeps
//! its own word (see `lynx_core::bots::bot_move`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use lynx_core::bots::bot_folder::{BotFolder, BotsRoot};
use lynx_core::bots::bot_move::{self, BotMoves, MoveError, MoveRequest, Moving};
use lynx_core::private_file;
use lynx_core::storage::Database;
use serde::Serialize;
use serde_json::Value;
use specta::Type;
use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use super::bot_chat::BotChat;
use super::bot_processes::BotProcesses;
use super::bot_thread;
use super::bot_triggers::BotTriggers;
use super::{host_bots, thread_import};
use crate::chat::chat_history::ChatHistory;
use crate::chat::chat_sessions::ChatSessions;
use crate::error::{AppError, IpcError};
use crate::orchestration::service::Orchestration;
use crate::process::blocking_task::run_blocking;
use crate::remote::RemoteState;
use crate::team::team_events::TeamChanged;

type Result<T> = std::result::Result<T, AppError>;

const COMPUTER: &str = "computer:";

fn refused(reason: &'static str) -> AppError {
    AppError::ChangeRefused(reason)
}

fn failed(error: impl ToString) -> AppError {
    AppError::TaskFailed(error.to_string())
}

fn bots_dir(app: &AppHandle) -> PathBuf {
    app.state::<Arc<BotsRoot>>().0.clone()
}

/// What this computer is called in a move's mark: another computer must not take it for itself.
fn this_computer(app: &AppHandle) -> Result<String> {
    let file = bots_dir(app).with_file_name("machine-id");
    if let Ok(id) = std::fs::read_to_string(&file) {
        return Ok(format!("{COMPUTER}{id}"));
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    private_file::write(&file, id.as_bytes()).map_err(failed)?;
    Ok(format!("{COMPUTER}{id}"))
}

/// One step on a machine: a host's, or this computer's with none.
fn step(
    app: &AppHandle,
    place: Option<&str>,
    request: MoveRequest,
) -> std::result::Result<Value, String> {
    match place {
        Some(host) => host_bots::move_step(app, host, request),
        None => BotMoves {
            bots: &bots_dir(app),
            database: app.state::<Arc<ChatHistory>>().database(),
            triggers: Some(app.state::<Arc<BotTriggers>>().inner()),
        }
        .handle(request)
        .map_err(|error: MoveError| error.to_string()),
    }
}

fn state(app: &AppHandle, place: Option<&str>, bot: &str) -> Result<Option<Moving>> {
    let answer = step(app, place, MoveRequest::State { id: bot.to_owned() }).map_err(failed)?;
    serde_json::from_value(answer).map_err(failed)
}

/// A bot of this computer is moved only stopped, with every thread in the chat's history.
fn prepare(app: &AppHandle, bot: &str) -> Result<()> {
    let root = bots_dir(app);
    let folder = BotFolder::existing(&root, bot)?;
    let history = app.state::<Arc<ChatHistory>>();
    let sessions = app.state::<Arc<ChatSessions>>();
    let prefix = format!("bot:{bot}:");
    let mut conversations = history
        .database()
        .chats_starting_with(&prefix)
        .map_err(failed)?;
    for conversation in conversations.clone() {
        conversations.extend(history.workers(&conversation).map_err(failed)?);
    }
    let busy = app.state::<Arc<BotChat>>().occupied(bot)
        || sessions.occupied(&prefix)
        || conversations.iter().any(|id| sessions.occupied(id))
        || app
            .state::<Arc<BotProcesses>>()
            .status(bot)
            .iter()
            .any(|command| command.running)
        || app
            .state::<Arc<Orchestration>>()
            .workers_of_bot(bot)?
            .iter()
            .any(|worker| worker.running);
    if busy {
        return Err(refused("The bot is busy. Stop it before moving it."));
    }
    for thread in bot_thread::ids(folder.dir()) {
        let Ok(dir) = bot_thread::dir(folder.dir(), &thread) else {
            continue;
        };
        thread_import::import(history.database(), &dir, bot, &thread).map_err(failed)?;
    }
    for conversation in &conversations {
        sessions.close(conversation);
    }
    history.flush_all().map_err(failed)?;
    Ok(())
}

/// Gives every conversation that arrived a thread of this computer. Safe to repeat.
fn adopt(bots: &Path, database: &Database, bot: &str) -> Result<()> {
    let folder = BotFolder::existing(bots, bot)?;
    let prefix = format!("bot:{bot}:");
    for chat in database.chat_activity(&prefix).map_err(failed)? {
        let thread = &chat.id[prefix.len()..];
        if bot_thread::adopt(folder.dir(), thread, &chat.title).is_ok() {
            continue;
        }
        // A host's first conversation is named `main`; a thread here has an id of its own.
        let Some(mut packed) = database.export_chat(&chat.id).map_err(failed)? else {
            continue;
        };
        let thread = uuid::Uuid::new_v4().simple().to_string();
        packed.id = format!("{prefix}{thread}");
        bot_thread::adopt(folder.dir(), &thread, &packed.title)?;
        database
            .replace_chats(&folder.dir().display().to_string(), &[packed])
            .map_err(failed)?;
        database.delete_chats(&[chat.id]).map_err(failed)?;
    }
    Ok(())
}

/// What follows a bot that left this computer or arrived on it.
fn settle(app: &AppHandle, from: Option<&str>, to: Option<&str>, bot: &str) -> Result<()> {
    match from {
        Some(host) => host_bots::forget_moved(app, host, bot)?,
        None => {
            app.state::<Arc<BotProcesses>>().stop_all(bot);
            match app.state::<Arc<Orchestration>>().remove_bot_members(bot) {
                Ok(removed) if removed > 0 => {
                    let _ = TeamChanged {}.emit(app);
                }
                Ok(_) => {}
                Err(error) => log::error!("could not remove bot {bot} from the team: {error}"),
            }
        }
    }
    match to {
        Some(host) => {
            // The bot is there either way; the list catches up at the next connection.
            if let Err(error) = host_bots::refresh(app, host) {
                log::info!("could not read a host's bots: {error}");
            }
        }
        None => adopt(
            &bots_dir(app),
            app.state::<Arc<ChatHistory>>().database(),
            bot,
        )?,
    }
    Ok(())
}

/// Where the bot is now, and the triggers that machine could not make again.
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BotMoved {
    pub id: String,
    pub lost_triggers: Vec<String>,
}

fn moved(app: &AppHandle, place: Option<&str>, bot: &str) -> BotMoved {
    let lost = step(app, place, MoveRequest::Lost { id: bot.to_owned() })
        .and_then(|answer| serde_json::from_value(answer).map_err(|error| error.to_string()));
    // The move is done; a machine that cannot say leaves only the log.
    let lost_triggers = lost.unwrap_or_else(|error| {
        log::warn!("could not read what did not move with {bot}: {error}");
        Vec::new()
    });
    BotMoved {
        id: shown(bot, place),
        lost_triggers,
    }
}

fn shown(bot: &str, place: Option<&str>) -> String {
    match place {
        Some(host) => format!("{bot}@{host}"),
        None => bot.to_owned(),
    }
}

/// Moves the bot to `target`, a host or this computer, and returns its id there. Naming the machine
/// it is on gives up a move under way.
fn move_bot(app: &AppHandle, id: &str, target: Option<&str>) -> Result<BotMoved> {
    let (bot, from) = match host_bots::split(id) {
        Some((bot, host)) => (bot, Some(host)),
        None => (id, None),
    };
    let remote = app.state::<Arc<RemoteState>>();
    if target.is_some_and(|host| remote.host_label(host).is_none()) {
        return Err(refused("That SSH host is not registered"));
    }
    let computer = this_computer(app)?;
    let named = |place: Option<&str>| place.map_or_else(|| computer.clone(), str::to_owned);
    if let Some(held) = state(app, from, bot)?
        && held.to != named(target)
    {
        let old = if held.to == computer {
            None
        } else if remote.host_label(&held.to).is_some() {
            Some(held.to.as_str())
        } else {
            return Err(refused(
                "This move was started on another computer. Finish it there.",
            ));
        };
        let finished = bot_move::give_up(
            &mut |request| step(app, from, request),
            &mut |request| step(app, old, request),
            bot,
            &held.transfer,
        )
        .map_err(failed)?;
        if finished {
            settle(app, from, old, bot)?;
            return Ok(moved(app, old, bot));
        }
    }
    if from == target {
        return Ok(BotMoved {
            id: id.to_owned(),
            lost_triggers: Vec::new(),
        });
    }
    if from.is_none() {
        prepare(app, bot)?;
    }
    bot_move::transfer(
        &mut |request| step(app, from, request),
        &mut |request| step(app, target, request),
        bot,
        &named(target),
    )
    .map_err(failed)?;
    settle(app, from, target, bot)?;
    Ok(moved(app, target, bot))
}

#[tauri::command]
#[specta::specta]
pub async fn bots_move(
    app: AppHandle,
    id: String,
    host: Option<String>,
) -> std::result::Result<BotMoved, IpcError> {
    run_blocking(move || move_bot(&app, &id, host.as_deref())).await
}

/// Whether a move of the bot was left unfinished.
#[tauri::command]
#[specta::specta]
pub async fn bots_move_state(app: AppHandle, id: String) -> std::result::Result<bool, IpcError> {
    run_blocking(move || {
        let (bot, from) = match host_bots::split(&id) {
            Some((bot, host)) => (bot, Some(host)),
            None => (id.as_str(), None),
        };
        Ok::<_, AppError>(state(&app, from, bot)?.is_some())
    })
    .await
}

#[cfg(test)]
mod tests {
    use lynx_core::bots::bot_folder::{self, NewBot};
    use lynx_core::storage::PackedChat;

    use super::*;

    #[test]
    fn a_hosts_first_conversation_arrives_as_a_thread_of_this_computer() {
        let temp = tempfile::tempdir().expect("temp");
        let bots = temp.path().join("bots");
        std::fs::create_dir_all(&bots).expect("bots");
        let bot = bot_folder::create(
            &bots,
            NewBot {
                name: "Bia".into(),
                color: "sky".into(),
                face: None,
                provider: "claude".into(),
                model: None,
                instructions: "Be Bia.".into(),
                team: None,
            },
        )
        .expect("bot")
        .id;
        let database = Database::open(&temp.path().join("app.db")).expect("database");
        database
            .replace_chats(
                "host",
                &[PackedChat {
                    id: format!("bot:{bot}:main"),
                    agent: "claude".into(),
                    title: "Hello".into(),
                    started_at: 1,
                    model: None,
                    effort: None,
                    mode: None,
                    messages: Vec::new(),
                }],
            )
            .expect("chat");

        adopt(&bots, &database, &bot).expect("adopt");
        adopt(&bots, &database, &bot).expect("repeat");

        let prefix = format!("bot:{bot}:");
        let chats = database.chat_activity(&prefix).expect("chats");
        assert_eq!(chats.len(), 1);
        let folder = BotFolder::existing(&bots, &bot).expect("folder");
        assert_eq!(
            chats[0].id,
            format!("{prefix}{}", bot_thread::ids(folder.dir())[0])
        );
        assert_eq!(chats[0].title, "Hello");
    }
}
