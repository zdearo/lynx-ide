//! Owner-controlled execution policy, deliberately outside folders writable by individual bots.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::chat::conversation_key::SessionKey;

pub const LOCAL_HOST: &str = "local";
const MAX_DOCUMENT_BYTES: u64 = 256 * 1024;
const MAX_GRANTS: usize = 256;
const FILE: &str = "bot-execution-policy.json";
static POLICY: Mutex<()> = Mutex::new(());

#[derive(Debug, Default, Copy, Clone, Eq, PartialEq, Type, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExecutionMode {
    #[default]
    Legacy,
    Worktree,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BotPolicy {
    mode: ExecutionMode,
    hosts: BTreeSet<String>,
    once: BTreeMap<String, Once>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Once {
    pub host: String,
    pub origin: String,
    pub member: String,
    pub worktree: String,
}

type Document = BTreeMap<String, BotPolicy>;

#[derive(Debug, PartialEq, Eq)]
pub enum WorkerAccess {
    Legacy,
    Persistent,
    Once,
}

#[derive(Debug, Clone, Copy, Type, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HostGrantChange {
    Allow,
    AllowTask,
    Revoke,
    RevokeTask,
}

fn path(bots: &Path) -> Result<PathBuf, String> {
    bots.parent()
        .map(|root| root.join(FILE))
        .ok_or_else(|| "The execution policy directory is unavailable.".into())
}

fn load(bots: &Path) -> Result<Document, String> {
    let file = path(bots)?;
    match fs::symlink_metadata(&file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(format!("Cannot read execution policy: {error}")),
        Ok(metadata) if !metadata.is_file() || metadata.len() > MAX_DOCUMENT_BYTES => {
            return Err("Execution policy is not a regular file of the expected size.".into());
        }
        Ok(_) => {}
    }
    let data = fs::read(file).map_err(|error| format!("Cannot read execution policy: {error}"))?;
    serde_json::from_slice(&data).map_err(|_| "The execution policy is invalid.".into())
}

fn change<T>(
    bots: &Path,
    bot: &str,
    apply: impl FnOnce(&mut BotPolicy) -> Result<T, String>,
) -> Result<T, String> {
    let _lock = POLICY.lock().unwrap_or_else(PoisonError::into_inner);
    let mut all = load(bots)?;
    let result = apply(all.entry(bot.to_owned()).or_default())?;
    let data = serde_json::to_vec(&all).map_err(|error| error.to_string())?;
    if data.len() as u64 > MAX_DOCUMENT_BYTES {
        return Err("The execution policy is too large.".into());
    }
    crate::private_file::write(&path(bots)?, &data)
        .map_err(|error| format!("Cannot save execution policy: {error}"))?;
    Ok(result)
}

pub fn initialize_new_bot(bots: &Path, bot: &str) -> Result<(), String> {
    change(bots, bot, |record| {
        *record = BotPolicy {
            mode: ExecutionMode::Worktree,
            ..BotPolicy::default()
        };
        Ok(())
    })
}

/// Drops a bot's policy record, for a creation that did not finish writing its folder.
pub fn remove_bot(bots: &Path, bot: &str) -> Result<(), String> {
    let _lock = POLICY.lock().unwrap_or_else(PoisonError::into_inner);
    let mut all = load(bots)?;
    if all.remove(bot).is_none() {
        return Ok(());
    }
    let data = serde_json::to_vec(&all).map_err(|error| error.to_string())?;
    crate::private_file::write(&path(bots)?, &data)
        .map_err(|error| format!("Cannot save execution policy: {error}"))
}

pub fn mode_for(bots: &Path, bot: &str) -> Result<ExecutionMode, String> {
    Ok(load(bots)?
        .get(bot)
        .map_or_else(ExecutionMode::default, |p| p.mode))
}

pub fn set_mode(bots: &Path, bot: &str, mode: ExecutionMode) -> Result<(), String> {
    change(bots, bot, |record| {
        if record.mode != mode {
            record.mode = mode;
            record.hosts.clear();
            record.once.clear();
        }
        Ok(())
    })
}

pub fn grants(bots: &Path, bot: &str) -> Result<(BTreeSet<String>, BTreeSet<String>), String> {
    let entry = load(bots)?.remove(bot).unwrap_or_default();
    Ok((entry.hosts, entry.once.into_keys().collect()))
}

pub fn change_host(
    bots: &Path,
    bot: &str,
    host: &str,
    policy: HostGrantChange,
    task: Option<(&str, Once)>,
) -> Result<(), String> {
    change(bots, bot, |record| {
        if record.mode != ExecutionMode::Worktree {
            return Err("Select Worktree only before assigning a host exception.".into());
        }
        match policy {
            HostGrantChange::Allow => {
                record.hosts.insert(host.to_owned());
            }
            HostGrantChange::Revoke => {
                record.hosts.remove(host);
                record.once.retain(|_, permit| permit.host != host);
            }
            HostGrantChange::RevokeTask => {
                let (id, permit) = task.ok_or("Choose a pending task.")?;
                if permit.host != host {
                    return Err("That task runs on a different host.".into());
                }
                record.once.remove(id);
            }
            HostGrantChange::AllowTask => {
                let (id, permit) = task.ok_or("Choose a pending task.")?;
                if permit.host != host {
                    return Err("That task runs on a different host.".into());
                }
                record.once.insert(id.to_owned(), permit);
            }
        }
        if record.hosts.len() + record.once.len() > MAX_GRANTS {
            return Err("Too many host permissions for this bot.".into());
        }
        Ok(())
    })
}

pub fn access(
    bots: &Path,
    bot: &str,
    request: &Once,
    work_id: Option<&str>,
    consume_once: bool,
) -> Result<WorkerAccess, String> {
    let all = load(bots)?;
    let Some(record) = all.get(bot) else {
        return Ok(WorkerAccess::Legacy);
    };
    if record.mode == ExecutionMode::Legacy {
        return Ok(WorkerAccess::Legacy);
    }
    // Shared and external conversations do not inherit access to this machine.
    if !matches!(request.origin.parse::<SessionKey>(), Ok(SessionKey::Thread { bot: owner, .. }) if owner == bot)
    {
        return Err("Host access is only available from the owner's direct bot chat.".into());
    }
    if record.hosts.contains(&request.host) {
        return Ok(WorkerAccess::Persistent);
    }
    if let Some(id) = work_id.filter(|id| record.once.get(*id) == Some(request)) {
        if consume_once {
            change(bots, bot, |record| {
                if record.mode != ExecutionMode::Worktree || record.once.get(id) != Some(request) {
                    return Err(
                        "The one-task host grant expired or changed. Ask the owner to update it."
                            .into(),
                    );
                }
                record.once.remove(id);
                Ok(())
            })?;
        }
        return Ok(WorkerAccess::Once);
    }
    Err("This agent terminal is not isolated to the worktree. Use the task command tool for isolated local commands, or have the owner grant access to this exact host.".into())
}

const ONE_TASK_SESSIONS: &str = "bot-one-task-terminals.json";

fn sessions_file(bots: &Path) -> Result<PathBuf, String> {
    bots.parent()
        .map(|root| root.join(ONE_TASK_SESSIONS))
        .ok_or_else(|| "The execution policy directory is unavailable.".into())
}

pub fn one_task_sessions(bots: &Path) -> Result<BTreeSet<String>, String> {
    let file = sessions_file(bots)?;
    match fs::symlink_metadata(&file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(error) => return Err(error.to_string()),
        Ok(metadata) if !metadata.is_file() || metadata.len() > MAX_DOCUMENT_BYTES => {
            return Err("The one-task worker registry is invalid.".into());
        }
        Ok(_) => {}
    }
    let bytes = fs::read(file).map_err(|error| error.to_string())?;
    serde_json::from_slice(&bytes).map_err(|_| "The one-task worker registry is invalid.".into())
}

pub fn set_one_task_session(bots: &Path, session: &str, active: bool) -> Result<(), String> {
    let _lock = POLICY.lock().unwrap_or_else(PoisonError::into_inner);
    let mut sessions = one_task_sessions(bots)?;
    let changed = if active {
        sessions.insert(session.to_owned())
    } else {
        sessions.remove(session)
    };
    if changed {
        let data = serde_json::to_vec(&sessions).map_err(|error| error.to_string())?;
        if data.len() as u64 > MAX_DOCUMENT_BYTES {
            return Err("Too many one-task workers are recorded.".into());
        }
        crate::private_file::write(&sessions_file(bots)?, &data)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (tempfile::TempDir, PathBuf, Once) {
        let temp = tempfile::tempdir().expect("temp root");
        let bots = temp.path().join("bots");
        let permit = Once {
            host: "my-debian".into(),
            origin: "bot:ada:thread-1".into(),
            member: "worker-1".into(),
            worktree: "/repo/worktree-1".into(),
        };
        (temp, bots, permit)
    }

    #[test]
    fn no_host_inheritance_and_revocation() {
        let (_directory, bots, permit) = fixture();
        assert_eq!(mode_for(&bots, "ada").unwrap(), ExecutionMode::Legacy);
        set_mode(&bots, "ada", ExecutionMode::Worktree).unwrap();
        assert!(access(&bots, "ada", &permit, None, true).is_err());
        change_host(&bots, "ada", &permit.host, HostGrantChange::Allow, None).unwrap();
        assert_eq!(
            access(&bots, "ada", &permit, None, true).unwrap(),
            WorkerAccess::Persistent
        );
        assert!(
            access(
                &bots,
                "ada",
                &Once {
                    host: "local".into(),
                    ..permit.clone()
                },
                None,
                true
            )
            .is_err()
        );
        assert!(
            access(
                &bots,
                "ada",
                &Once {
                    origin: "bot:ada:ch-room".into(),
                    ..permit.clone()
                },
                None,
                true
            )
            .is_err()
        );
        assert!(
            access(&bots, "other", &permit, None, true).is_ok_and(|x| x == WorkerAccess::Legacy)
        );
        change_host(&bots, "ada", &permit.host, HostGrantChange::Revoke, None).unwrap();
        assert!(access(&bots, "ada", &permit, None, true).is_err());
    }

    #[test]
    fn one_launch_binds_generation_worktree_and_origin() {
        let (_directory, bots, permit) = fixture();
        set_mode(&bots, "ada", ExecutionMode::Worktree).unwrap();
        change_host(
            &bots,
            "ada",
            &permit.host,
            HostGrantChange::AllowTask,
            Some(("generation-1", permit.clone())),
        )
        .unwrap();
        assert!(access(&bots, "ada", &permit, Some("generation-2"), true).is_err());
        assert!(
            access(
                &bots,
                "ada",
                &Once {
                    worktree: "/other".into(),
                    ..permit.clone()
                },
                Some("generation-1"),
                true
            )
            .is_err()
        );
        assert_eq!(
            access(&bots, "ada", &permit, Some("generation-1"), false).unwrap(),
            WorkerAccess::Once
        );
        assert_eq!(
            access(&bots, "ada", &permit, Some("generation-1"), true).unwrap(),
            WorkerAccess::Once
        );
        assert!(access(&bots, "ada", &permit, Some("generation-1"), true).is_err());
    }

    #[test]
    fn reused_bot_id_does_not_inherit_host_permissions() {
        let (_directory, bots, permit) = fixture();
        set_mode(&bots, "ada", ExecutionMode::Worktree).unwrap();
        change_host(&bots, "ada", &permit.host, HostGrantChange::Allow, None).unwrap();
        initialize_new_bot(&bots, "ada").unwrap();
        assert_eq!(mode_for(&bots, "ada").unwrap(), ExecutionMode::Worktree);
        assert!(access(&bots, "ada", &permit, None, true).is_err());
    }

    #[test]
    fn one_task_worker_record_survives_policy_changes_and_id_reuse() {
        let (_directory, bots, _) = fixture();
        set_one_task_session(&bots, "live", true).unwrap();
        initialize_new_bot(&bots, "ada").unwrap();
        assert!(one_task_sessions(&bots).unwrap().contains("live"));
        set_one_task_session(&bots, "live", false).unwrap();
        assert!(one_task_sessions(&bots).unwrap().is_empty());
    }

    #[test]
    fn bad_policy_never_reverts_to_legacy() {
        let (directory, bots, permit) = fixture();
        fs::write(directory.path().join(FILE), b"bad document").unwrap();
        assert!(mode_for(&bots, "ada").is_err());
        assert!(access(&bots, "ada", &permit, None, true).is_err());
    }
}
