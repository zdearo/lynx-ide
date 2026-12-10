//! Managed remote Team workers exchange only scoped activity and explicit task
//! reports over the registered SSH connection. There is no listening socket,
//! no access to the local hook hub, and no client/provider credential forwarding.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agents::harness::{HarnessId, executable_name};
use crate::agents::{launch_line::launch_line_with_effort, omp_hooks};
use crate::changes::turn_changes::{self, TurnChanges, TurnSnapshot, TurnWindow};
use crate::config::app_config::{AgentEffort, LaunchMode};

use super::project::{self, RemoteCheckout};

const HELPER: &str = concat!(include_str!("worker.py"), "\n", include_str!("project.py"));
pub(crate) const REPORT_INSTRUCTIONS: &str = "When you finish or cannot finish, use the shell command `lynx-report done 'short summary'` (or `lynx-report failed 'reason'`). A chat reply alone does not record a result for your Team. When answering a teammate's question, start the report with its [q-...] mark.";
const RUNTIME: &str = include_str!("worker_runtime.py");
const OPENCODE_PLUGIN: &str = include_str!("../agents/opencode_status.js");
const REQUEST_TIMEOUT: Duration = Duration::from_secs(18);
const PREPARE_TIMEOUT: Duration = Duration::from_secs(44);

#[derive(Serialize)]
#[allow(clippy::enum_variant_names)] // The fixed wire operations use a worker-specific namespace.
#[serde(
    tag = "operation",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Request<'a> {
    WorkerCheck {
        checkout: &'a RemoteCheckout,
        harness: &'a str,
    },
    WorkerPrepare {
        checkout: &'a RemoteCheckout,
        harness: &'a str,
        flags: Vec<&'a str>,
        unattended: bool,
        prompt: &'a str,
        runtime_source: &'a str,
        plugin_source: &'a str,
    },
    WorkerPoll {
        run: &'a str,
        checkout: &'a RemoteCheckout,
        ack: u64,
        restore: bool,
    },
    WorkerRemove {
        run: &'a str,
    },
    WorkerNewWorktree {
        checkout: &'a RemoteCheckout,
        name: &'a str,
    },
    WorkerSnapshot {
        checkout: &'a RemoteCheckout,
        watch: Vec<&'a str>,
        ending: bool,
        before: Option<&'a str>,
    },
    WorkerLand {
        checkout: &'a RemoteCheckout,
        target: &'a RemoteCheckout,
    },
}

#[derive(Debug, Deserialize)]
pub(crate) struct RemoteWorker {
    pub run: String,
    pub command: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkerPoll {
    pub events: Vec<Sequenced>,
    pub latest_hook: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Sequenced {
    pub id: u64,
    #[serde(flatten)]
    pub event: WorkerEvent,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum WorkerEvent {
    Hook { payload: Value },
    Report { outcome: String, summary: String },
    Exit { code: i32 },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    snapshot: TurnSnapshot,
    committed: Vec<String>,
    committed_truncated: bool,
}

pub(crate) fn exit_hook(harness: HarnessId) -> Value {
    match harness {
        HarnessId::Claude | HarnessId::Codex => serde_json::json!({"hook_event_name":"SessionEnd"}),
        HarnessId::Opencode => serde_json::json!({"type":"session.deleted"}),
        HarnessId::Omp => serde_json::json!({"hook_event_name":"session_shutdown"}),
    }
}

pub(crate) fn check(
    alias: &str,
    checkout: &RemoteCheckout,
    harness: HarnessId,
) -> Result<(), String> {
    project::request_with(
        alias,
        HELPER,
        &Request::WorkerCheck {
            checkout,
            harness: executable_name(harness),
        },
        REQUEST_TIMEOUT,
    )
}

pub(crate) struct WorkerLaunch<'a> {
    pub harness: HarnessId,
    pub unattended: bool,
    pub effort: Option<AgentEffort>,
    pub model: Option<&'a str>,
    pub prompt: &'a str,
}

pub(crate) fn prepare(
    alias: &str,
    checkout: &RemoteCheckout,
    launch: WorkerLaunch<'_>,
    mode: LaunchMode,
) -> Result<RemoteWorker, String> {
    // Local custom shell arguments may contain paths, variables or API keys.
    // Honor the common model/effort/mode only; use host-native CLI configuration.
    let line = launch_line_with_effort(launch.harness, mode, &Default::default(), launch.effort);
    let omp = if launch.harness == HarnessId::Omp {
        omp_hooks::extension_source(std::path::Path::new("__LYNX_RELAY_PATH__"), "omp")
    } else {
        String::new()
    };
    let plugin_source = match launch.harness {
        HarnessId::Omp => omp.as_str(),
        HarnessId::Opencode => OPENCODE_PLUGIN,
        _ => "",
    };
    let mut flags: Vec<&str> = line.split_ascii_whitespace().skip(1).collect();
    if let Some(model) = launch.model {
        flags.extend(["--model", model]);
    }
    let prompt = format!("{}\n\n{REPORT_INSTRUCTIONS}", launch.prompt);
    let worker: RemoteWorker = project::request_with(
        alias,
        HELPER,
        &Request::WorkerPrepare {
            checkout,
            harness: executable_name(launch.harness),
            flags,
            unattended: launch.unattended,
            prompt: &prompt,
            runtime_source: RUNTIME,
            plugin_source,
        },
        REQUEST_TIMEOUT,
    )?;
    // Parse and validate this frame before allowing shell input. This is also
    // the exact shape we accept when reattaching a recorded worker.
    if run_for_path(&worker.command, launch.harness) != Some(worker.run.as_str()) {
        return Err("The SSH host returned an invalid Team worker launch path.".to_owned());
    }
    Ok(worker)
}

fn run_for_path(command: &str, harness: HarnessId) -> Option<&str> {
    if !command.starts_with('/') || command.len() > 900 || command.chars().any(char::is_control) {
        return None;
    }
    let (directory, executable) = command.rsplit_once('/')?;
    let (parent, run) = directory.rsplit_once('/')?;
    let id = run.strip_prefix("lynx-worker-")?;
    (parent.ends_with("/.lynx-ssh-workers")
        && executable == executable_name(harness)
        && (8..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
    .then_some(run)
}

pub(crate) fn recorded_run(command: &str, harness: HarnessId) -> Option<String> {
    let path = if let Some(inner) = command
        .strip_prefix('\'')
        .and_then(|text| text.strip_suffix('\''))
    {
        inner.replace("'\\''", "'")
    } else {
        command.to_owned()
    };
    // Do not accept a general command line from history; only our own quoting.
    if crate::orchestration::service::quote_for_shell(&path, false) != command {
        return None;
    }
    run_for_path(&path, harness).map(str::to_owned)
}

pub(crate) fn poll(
    alias: &str,
    checkout: &RemoteCheckout,
    run: &str,
    ack: u64,
    restore: bool,
) -> Result<WorkerPoll, String> {
    let batch: WorkerPoll = project::request_with(
        alias,
        HELPER,
        &Request::WorkerPoll {
            run,
            checkout,
            ack,
            restore,
        },
        REQUEST_TIMEOUT,
    )?;
    let mut previous = ack;
    if batch.events.len() > 32
        || batch.events.iter().any(|entry| {
            let unordered = entry.id <= previous;
            previous = entry.id;
            unordered
        })
    {
        return Err("The SSH host returned an invalid worker event sequence.".to_owned());
    }
    Ok(batch)
}

pub(crate) fn remove(alias: &str, run: &str) {
    let _ = project::request_with::<()>(
        alias,
        HELPER,
        &Request::WorkerRemove { run },
        REQUEST_TIMEOUT,
    );
}

pub(crate) fn create_worktree(
    alias: &str,
    checkout: &RemoteCheckout,
    name: &str,
) -> Result<RemoteCheckout, String> {
    project::request_with(
        alias,
        HELPER,
        &Request::WorkerNewWorktree { checkout, name },
        PREPARE_TIMEOUT,
    )
}

pub(crate) fn begin_turn(alias: &str, checkout: &RemoteCheckout) -> Result<TurnSnapshot, String> {
    let start: Snapshot = project::request_with(
        alias,
        HELPER,
        &Request::WorkerSnapshot {
            checkout,
            watch: vec![],
            ending: false,
            before: None,
        },
        REQUEST_TIMEOUT,
    )?;
    Ok(start.snapshot)
}

pub(crate) fn end_turn(
    alias: &str,
    checkout: &RemoteCheckout,
    begin: &TurnSnapshot,
    window: TurnWindow,
) -> Result<TurnChanges, String> {
    let end: Snapshot = project::request_with(
        alias,
        HELPER,
        &Request::WorkerSnapshot {
            checkout,
            watch: begin.watched_paths().collect(),
            ending: true,
            before: begin.head.as_deref(),
        },
        REQUEST_TIMEOUT,
    )?;
    Ok(turn_changes::summarize_snapshots(
        begin,
        &end.snapshot,
        window,
        &end.committed,
        end.committed_truncated,
    ))
}

pub(crate) fn land(
    alias: &str,
    checkout: &RemoteCheckout,
    target: &RemoteCheckout,
) -> Result<String, String> {
    project::request_with(
        alias,
        HELPER,
        &Request::WorkerLand { checkout, target },
        REQUEST_TIMEOUT,
    )
}

#[cfg(all(test, unix))]
#[path = "worker_tests.rs"]
mod tests;
