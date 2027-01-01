//! What a machine still needs before Lynx can use it, and the visible terminals that solve it.

use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use specta::Type;

use lynx_pty_daemon::server::VERSION_FILE;
use lynx_server::terminal_daemon::DAEMON_VERSION;

use super::host_setup::{self, HostSetupReport};
use super::ssh_io::{RemoteTerminalInvocation, run_capped};
use super::{host_script, ssh, ssh_config};

const SSH_TIMEOUT: Duration = Duration::from_secs(12);
const AGENTS_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum MachineAgent {
    Claude,
    Codex,
    Opencode,
}

impl MachineAgent {
    const ALL: [Self; 3] = [Self::Claude, Self::Codex, Self::Opencode];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SshState {
    Ready,
    UnknownHost,
    ChangedKey,
    NoKey,
    Unreachable,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentState {
    pub agent: MachineAgent,
    pub installed: bool,
    pub signed_in: bool,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MachineCheck {
    pub ssh: SshState,
    /// What OpenSSH or the check said when something failed.
    pub detail: Option<String>,
    /// `SHA256:… (ED25519)` of a host not yet trusted.
    pub fingerprint: Option<String>,
    pub tools: Option<HostSetupReport>,
    pub agents: Vec<AgentState>,
    pub gh_signed_in: bool,
    pub health: Option<MachineHealth>,
}

#[derive(Debug, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MachineHealth {
    /// Free and total disk where the account lives, and available and total memory.
    pub disk_free_mib: u32,
    pub disk_mib: u32,
    pub memory_free_mib: u32,
    pub memory_mib: u32,
    /// The host's terminals still run on the server of an earlier Lynx.
    pub server_outdated: bool,
}

/// What the person asked a terminal to do on the machine.
#[derive(Debug, Clone, Copy, Deserialize, Type)]
#[serde(rename_all = "camelCase", tag = "kind", content = "agent")]
pub enum MachineTask {
    CopyKey,
    Install(MachineAgent),
    SignIn(MachineAgent),
    SignInGithub,
}

impl MachineCheck {
    fn stopped(ssh: SshState, detail: String) -> Self {
        Self {
            ssh,
            detail: Some(detail),
            fingerprint: None,
            tools: None,
            agents: Vec::new(),
            gh_signed_in: false,
            health: None,
        }
    }
}

pub(super) fn check(alias: &str) -> Result<MachineCheck, String> {
    let mut command = ssh::command(alias)?;
    command.args(["-T", "-o", "ClearAllForwardings=yes", "--", alias, "true"]);
    let failure = match run_capped(&mut command, Vec::new(), SSH_TIMEOUT) {
        Ok(output) if output.status.success() => None,
        Ok(output) => Some(String::from_utf8_lossy(&output.stderr).into_owned()),
        Err(error) => Some(error),
    };
    if let Some(stderr) = failure {
        let state = classify(&stderr);
        let mut report =
            MachineCheck::stopped(state, ssh::probe_failure(&stderr, "exit status 255"));
        if state == SshState::UnknownHost {
            report.fingerprint = offered_key(alias).ok().map(|(_, fingerprint)| fingerprint);
        }
        return Ok(report);
    }
    let tools = host_setup::check(alias)?;
    let output = host_script::run(
        alias,
        &AGENTS_SCRIPT.replace("%VERSION%", VERSION_FILE),
        Vec::new(),
        AGENTS_TIMEOUT,
    )?;
    let output = String::from_utf8_lossy(&output);
    let (agents, gh_signed_in) =
        parse_agents(&output).ok_or("The machine did not answer the agent check.")?;
    Ok(MachineCheck {
        ssh: SshState::Ready,
        detail: None,
        fingerprint: None,
        tools: Some(tools),
        agents,
        gh_signed_in,
        health: parse_health(&output),
    })
}

fn classify(stderr: &str) -> SshState {
    if stderr.contains("REMOTE HOST IDENTIFICATION HAS CHANGED") {
        SshState::ChangedKey
    } else if stderr.contains("Host key verification failed") {
        SshState::UnknownHost
    } else if stderr.contains("Permission denied") {
        SshState::NoKey
    } else {
        SshState::Unreachable
    }
}

const AGENTS_SCRIPT: &str = r#"
state() {
    command -v "$1" >/dev/null 2>&1 || { echo missing; return; }
    if "$2"; then echo ready; else echo signedOut; fi
}
in_claude() { timeout 10 claude auth status </dev/null 2>/dev/null | grep -q '"loggedIn": *true'; }
in_codex() { codex login status </dev/null >/dev/null 2>&1; }
in_opencode() { grep -q '"type"' "${XDG_DATA_HOME:-$HOME/.local/share}/opencode/auth.json" 2>/dev/null; }
gh=signedOut
gh auth status </dev/null >/dev/null 2>&1 && gh=ready
# Sizes in MiB; the version file exists only while a terminal daemon runs.
disk=$(df -Pk "$HOME" 2>/dev/null | awk 'NR==2 { printf "%d %d", $4 / 1024, $2 / 1024 }')
memory=$(awk '/^MemAvailable:/ { free = $2 } /^MemTotal:/ { total = $2 } END { printf "%d %d", free / 1024, total / 1024 }' /proc/meminfo)
printf '\nLYNX_HEALTH_V1 %s %s %s\n' "${disk:-0 0}" "$memory" "$(cat "$HOME/.lynx-server/daemon/pty-v1/%VERSION%" 2>/dev/null)"
printf '\nLYNX_AGENTS_V1 %s %s %s %s\n' "$(state claude in_claude)" "$(state codex in_codex)" "$(state opencode in_opencode)" "$gh"
"#;

fn parse_agents(output: &str) -> Option<(Vec<AgentState>, bool)> {
    let fields: Vec<_> = output
        .lines()
        .find_map(|line| line.strip_prefix("LYNX_AGENTS_V1 "))?
        .split_whitespace()
        .collect();
    let [claude, codex, opencode, gh] = fields.as_slice() else {
        return None;
    };
    let agents = MachineAgent::ALL
        .into_iter()
        .zip([claude, codex, opencode])
        .map(|(agent, state)| AgentState {
            agent,
            installed: **state != *"missing",
            signed_in: **state == *"ready",
        })
        .collect();
    Some((agents, *gh == "ready"))
}

fn parse_health(output: &str) -> Option<MachineHealth> {
    let mut fields = output
        .lines()
        .find_map(|line| line.strip_prefix("LYNX_HEALTH_V1 "))?
        .split_whitespace();
    let mut number = || fields.next()?.parse().ok();
    let (disk_free_mib, disk_mib, memory_free_mib, memory_mib) =
        (number()?, number()?, number()?, number()?);
    Some(MachineHealth {
        disk_free_mib,
        disk_mib,
        memory_free_mib,
        memory_mib,
        server_outdated: fields
            .next()
            .is_some_and(|running| running != DAEMON_VERSION),
    })
}

/// The key the host presents, read into a throwaway file through the person's own SSH config
/// (jumps and ports included), with its fingerprint.
fn offered_key(alias: &str) -> Result<(String, String), String> {
    let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
    let file = dir.path().join("known_hosts");
    let known = format!("UserKnownHostsFile=\"{}\"", file.display());
    let mut command = ssh::command_with(
        alias,
        &[
            "StrictHostKeyChecking=accept-new",
            "GlobalKnownHostsFile=/dev/null",
            "HashKnownHosts=no",
            &known,
        ],
    )?;
    command.args(["-T", "-o", "ClearAllForwardings=yes", "--", alias, "true"]);
    // Signing in may well fail; the key is written before that.
    let _ = run_capped(&mut command, Vec::new(), SSH_TIMEOUT);
    let lines =
        std::fs::read_to_string(&file).map_err(|_| "The host did not present a key.".to_owned())?;
    let mut keygen = Command::new("ssh-keygen");
    keygen.arg("-lf").arg(&file);
    let output = run_capped(&mut keygen, Vec::new(), SSH_TIMEOUT)?;
    let text = String::from_utf8_lossy(&output.stdout);
    let fingerprint = fingerprint_of(&text).ok_or("Could not read the host key.")?;
    Ok((lines, fingerprint))
}

/// `256 SHA256:abc host (ED25519)` → `SHA256:abc (ED25519)`.
fn fingerprint_of(listing: &str) -> Option<String> {
    let line = listing.lines().next()?;
    let hash = line
        .split_whitespace()
        .find(|word| word.starts_with("SHA256:"))?;
    let kind = line.split_whitespace().last()?;
    Some(format!("{hash} {kind}"))
}

/// Trusts the host only if it still presents the key the person confirmed.
pub(super) fn trust(alias: &str, fingerprint: &str) -> Result<(), String> {
    let (lines, offered) = offered_key(alias)?;
    if offered != fingerprint {
        return Err("The host now presents a different key. Check it again.".to_owned());
    }
    ssh_config::append_private(&ssh_config::ssh_dir()?.join("known_hosts"), &lines)
}

pub(super) fn task_invocation(
    alias: &str,
    task: MachineTask,
) -> Result<RemoteTerminalInvocation, String> {
    let script = match task {
        MachineTask::CopyKey => return copy_key(alias),
        MachineTask::Install(MachineAgent::Claude) => {
            "curl -fsSL https://claude.ai/install.sh | bash"
        }
        MachineTask::Install(MachineAgent::Codex) => {
            "curl -fsSL https://chatgpt.com/codex/install.sh | sh"
        }
        MachineTask::Install(MachineAgent::Opencode) => {
            "curl -fsSL https://opencode.ai/install | bash"
        }
        MachineTask::SignIn(MachineAgent::Claude) => "claude auth login",
        MachineTask::SignIn(MachineAgent::Codex) => "codex login --device-auth",
        MachineTask::SignIn(MachineAgent::Opencode) => "opencode auth login",
        MachineTask::SignInGithub => "gh auth login && gh auth setup-git",
    };
    // The command is shown before it runs.
    host_script::terminal(
        alias,
        &format!("printf '$ %s\\n' {}\n{script}", ssh::shell_word(script)),
    )
}

/// `ssh` asks for the password itself, in the terminal; Lynx never sees or keeps it.
fn copy_key(alias: &str) -> Result<RemoteTerminalInvocation, String> {
    let key = public_key(alias)?;
    let mut command = ssh::command_with(alias, &["BatchMode=no", "NumberOfPasswordPrompts=3"])?;
    command.args([
        "-o",
        "ClearAllForwardings=yes",
        "-tt",
        "-e",
        "none",
        "--",
        alias,
    ]);
    command.arg(format!(
        "exec sh -c {} lynx-key {}",
        ssh::shell_word(
            "umask 077; mkdir -p ~/.ssh && { grep -qxF \"$1\" ~/.ssh/authorized_keys 2>/dev/null || printf '\\n%s\\n' \"$1\" >> ~/.ssh/authorized_keys; }"
        ),
        ssh::shell_word(&key),
    ));
    host_script::invocation(&command)
}

/// The key SSH would offer: one of the alias's identity files, else the agent's, else a new one.
fn public_key(alias: &str) -> Result<String, String> {
    if !ssh::valid_alias(alias) {
        return Err("Invalid SSH alias.".to_owned());
    }
    let mut command = Command::new("ssh");
    command.args(["-G", "--", alias]);
    let config = run_capped(&mut command, Vec::new(), SSH_TIMEOUT)?;
    let ssh_dir = ssh_config::ssh_dir()?;
    let home = ssh_dir.parent().ok_or("The home directory is unknown.")?;
    let read = |path: std::path::PathBuf| {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| key_line(&text))
    };
    let identity = String::from_utf8_lossy(&config.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix("identityfile "))
        .find_map(|file| {
            let path = match file.strip_prefix("~/") {
                Some(rest) => home.join(rest),
                None => file.into(),
            };
            read(format!("{}.pub", path.display()).into())
        });
    if let Some(key) = identity {
        return Ok(key);
    }
    let mut agent = Command::new("ssh-add");
    agent.arg("-L");
    if let Some(key) = run_capped(&mut agent, Vec::new(), SSH_TIMEOUT)
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| key_line(&String::from_utf8_lossy(&output.stdout)))
    {
        return Ok(key);
    }
    let file = ssh_dir.join("id_ed25519");
    if !file.exists() {
        ssh_config::append_private(&ssh_dir.join("known_hosts"), "")?;
        let mut keygen = Command::new("ssh-keygen");
        keygen
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&file);
        run_capped(&mut keygen, Vec::new(), SSH_TIMEOUT)?;
    }
    read(ssh_dir.join("id_ed25519.pub")).ok_or_else(|| "No SSH public key was found.".to_owned())
}

fn key_line(text: &str) -> Option<String> {
    let line = text.lines().next()?.trim();
    (line.starts_with("ssh-") || line.starts_with("ecdsa-") || line.starts_with("sk-"))
        .then(|| line.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_ssh_failures_apart() {
        assert_eq!(
            classify("Host key verification failed."),
            SshState::UnknownHost
        );
        assert_eq!(
            classify("a: Permission denied (publickey)."),
            SshState::NoKey
        );
        assert_eq!(
            classify("REMOTE HOST IDENTIFICATION HAS CHANGED!\nHost key verification failed."),
            SshState::ChangedKey
        );
        assert_eq!(classify("Connection timed out"), SshState::Unreachable);
    }

    #[test]
    fn reads_agents_and_fingerprints_past_a_banner() {
        let (agents, gh) =
            parse_agents("hello\n\nLYNX_AGENTS_V1 ready signedOut missing signedOut\n").unwrap();
        assert!(agents[0].signed_in && agents[1].installed && !agents[1].signed_in);
        assert!(!agents[2].installed && !gh);
        assert_eq!(
            fingerprint_of("256 SHA256:abc 10.0.0.2 (ED25519)\n").as_deref(),
            Some("SHA256:abc (ED25519)")
        );
    }

    #[test]
    fn reads_health_and_an_older_terminal_daemon() {
        let health = parse_health("LYNX_HEALTH_V1 10 20 30 40\n").unwrap();
        assert!(!health.server_outdated);
        assert_eq!((health.disk_free_mib, health.memory_mib), (10, 40));
        assert!(
            parse_health("LYNX_HEALTH_V1 10 20 30 40 0.0.1\n")
                .unwrap()
                .server_outdated
        );
    }
}
