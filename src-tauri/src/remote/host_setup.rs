//! Initial host preparation before Python, Git or tmux are available.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use specta::Type;

use super::{
    legacy_ssh::{self, RemoteTerminalInvocation},
    ssh,
    terminal::{RemoteTerminalEvent, RemoteTerminals},
};

const SCRIPT: &str = include_str!("host_setup.sh");
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(240);
// A webview double-click or two open controls must not start concurrent updates.
static INSTALLING: AtomicBool = AtomicBool::new(false);

struct InstallGuard;

impl InstallGuard {
    fn acquire() -> Result<Self, String> {
        INSTALLING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| Self)
            .map_err(|_| "Another host installation is still running.".to_owned())
    }
}

impl Drop for InstallGuard {
    fn drop(&mut self) {
        INSTALLING.store(false, Ordering::Release);
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, Type)]
#[serde(rename_all = "camelCase")]
pub enum HostSetupPackage {
    Git,
    Python3,
    Tmux,
}

impl HostSetupPackage {
    fn token(self) -> &'static str {
        match self {
            Self::Git => "git",
            Self::Python3 => "python3",
            Self::Tmux => "tmux",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
enum RequirementState {
    Ready,
    Missing,
    Outdated,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
enum HostSetupManager {
    Apt,
    Dnf,
    Yum,
    Pacman,
    Zypper,
    Apk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
enum HostSetupPrivilege {
    Root,
    Sudo,
    SudoPrompt,
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
enum HostSetupResult {
    Checked,
    Installed,
    InstallFailed,
    ManualRequired,
}

#[derive(Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HostSetupReport {
    git: RequirementState,
    python3: RequirementState,
    tmux: RequirementState,
    manager: Option<HostSetupManager>,
    privilege: HostSetupPrivilege,
    result: HostSetupResult,
}

pub(super) fn check(alias: &str) -> Result<HostSetupReport, String> {
    run(alias, &[], CHECK_TIMEOUT)
}

pub(super) fn install(
    alias: &str,
    approved: &[HostSetupPackage],
) -> Result<HostSetupReport, String> {
    validate_approved(approved)?;
    let _guard = InstallGuard::acquire()?;
    run(alias, approved, INSTALL_TIMEOUT)
}

fn validate_approved(approved: &[HostSetupPackage]) -> Result<(), String> {
    if approved.is_empty()
        || approved.len() > 3
        || approved
            .iter()
            .enumerate()
            .any(|(idx, p)| approved[..idx].contains(p))
    {
        return Err("Choose the tools to install first.".into());
    }
    Ok(())
}

fn approved_tokens(approved: &[HostSetupPackage]) -> String {
    approved
        .iter()
        .map(|package| package.token())
        .collect::<Vec<_>>()
        .join(" ")
}

fn interactive_invocation(
    alias: &str,
    approved: &[HostSetupPackage],
) -> Result<RemoteTerminalInvocation, String> {
    validate_approved(approved)?;
    let mut command = ssh::command(alias)?;
    // This is a one-shot installer, not a shell and not a tmux session.
    // Sudo reads its own non-echoed password from the remote PTY.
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
        "exec sh -c {} lynx-setup install_interactive {}",
        ssh::shell_word(SCRIPT),
        approved_tokens(approved),
    ));
    let as_utf8 = |arg: &std::ffi::OsStr| {
        arg.to_str()
            .map(str::to_owned)
            .ok_or_else(|| "The local SSH options are not UTF-8.".to_owned())
    };
    Ok(RemoteTerminalInvocation {
        executable: as_utf8(command.get_program())?,
        args: command.get_args().map(as_utf8).collect::<Result<_, _>>()?,
    })
}

pub(super) fn open_interactive(
    terminals: &RemoteTerminals,
    alias: &str,
    approved: &[HostSetupPackage],
    cols: u16,
    rows: u16,
    sink: impl Fn(RemoteTerminalEvent) -> bool + Send + 'static,
) -> Result<String, String> {
    let invocation = interactive_invocation(alias, approved)?;
    let guard = InstallGuard::acquire()?;
    terminals
        .open(
            &format!("setup:{alias}"),
            invocation,
            cols,
            rows,
            move |event| {
                let _hold_until_transport_retires = &guard;
                sink(event)
            },
        )
        .map_err(|error| error.to_string())
}

fn run(
    alias: &str,
    approved: &[HostSetupPackage],
    timeout: Duration,
) -> Result<HostSetupReport, String> {
    // OpenSSH joins the remote argv into one shell command. The only variable
    // arguments here are enum constants; the alias itself is validated locally.
    let mut command = ssh::command(alias)?;
    command.args(["-o", "ClearAllForwardings=yes", "-T", "--", alias]);
    if approved.is_empty() {
        command.arg("exec sh -s -- check");
    } else {
        command.arg(format!(
            "exec sh -s -- install {}",
            approved_tokens(approved)
        ));
    }
    let output = legacy_ssh::run_capped(&mut command, SCRIPT.as_bytes().to_vec(), timeout)
        .map_err(|_| "Host setup could not finish. Check again before retrying.".to_owned())?;
    if !output.status.success() {
        return Err(ssh::probe_failure(
            &String::from_utf8_lossy(&output.stderr),
            &output.status.to_string(),
        ));
    }
    parse_report(&output.stdout)
        .ok_or_else(|| "The SSH host did not return a valid setup report.".into())
}

fn parse_report(bytes: &[u8]) -> Option<HostSetupReport> {
    let response = std::str::from_utf8(bytes).ok()?;
    // SSH config or a login shell can print a banner. Accept exactly one
    // protocol line, and never surface arbitrary remote text as a command.
    let mut records = response
        .lines()
        .filter_map(|line| line.strip_prefix("LYNX_HOST_SETUP_V2 "));
    let fields: Vec<_> = records.next()?.split_ascii_whitespace().collect();
    let [git, python, tmux, manager, privilege, result] = fields.as_slice() else {
        return None;
    };
    if records.next().is_some() {
        return None;
    }
    fn requirement(value: &str) -> Option<RequirementState> {
        match value {
            "ready" => Some(RequirementState::Ready),
            "missing" => Some(RequirementState::Missing),
            "outdated" => Some(RequirementState::Outdated),
            "unavailable" => Some(RequirementState::Unavailable),
            _ => None,
        }
    }
    Some(HostSetupReport {
        git: requirement(git)?,
        python3: requirement(python)?,
        tmux: requirement(tmux)?,
        manager: match *manager {
            "none" => None,
            "apt" => Some(HostSetupManager::Apt),
            "dnf" => Some(HostSetupManager::Dnf),
            "yum" => Some(HostSetupManager::Yum),
            "pacman" => Some(HostSetupManager::Pacman),
            "zypper" => Some(HostSetupManager::Zypper),
            "apk" => Some(HostSetupManager::Apk),
            _ => return None,
        },
        privilege: match *privilege {
            "root" => HostSetupPrivilege::Root,
            "sudo" => HostSetupPrivilege::Sudo,
            "sudo_prompt" => HostSetupPrivilege::SudoPrompt,
            "manual" => HostSetupPrivilege::Manual,
            _ => return None,
        },
        result: match *result {
            "checked" => HostSetupResult::Checked,
            "installed" => HostSetupResult::Installed,
            "install_failed" => HostSetupResult::InstallFailed,
            "manual_required" => HostSetupResult::ManualRequired,
            _ => return None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_protocol_ignores_a_banner_and_reads_tool_states() {
        let report = parse_report(
            b"Welcome\nLYNX_HOST_SETUP_V2 ready outdated missing apt manual checked\n",
        )
        .unwrap();
        assert_eq!(report.python3, RequirementState::Outdated);
        assert_eq!(report.tmux, RequirementState::Missing);
        assert_eq!(report.manager, Some(HostSetupManager::Apt));
        assert_eq!(report.privilege, HostSetupPrivilege::Manual);
    }

    #[test]
    fn setup_protocol_rejects_unexpected_fields_and_duplicate_records() {
        assert!(
            parse_report(b"LYNX_HOST_SETUP_V2 ready ready ready apt sudo checked extra").is_none()
        );
        let first = "LYNX_HOST_SETUP_V2 ready ready ready apt sudo checked";
        assert!(parse_report(format!("{first}\n{first}").as_bytes()).is_none());
        assert!(parse_report(b"LYNX_HOST_SETUP_V2 ready ready ready curl root checked").is_none());
    }

    #[test]
    fn interactive_install_requests_a_pty_with_a_fixed_command_not_a_shell() {
        let launch = interactive_invocation("lynx-box", &[HostSetupPackage::Tmux]).unwrap();
        assert!(launch.args.iter().any(|arg| arg == "-tt"));
        assert!(
            launch
                .args
                .iter()
                .any(|arg| arg == "StrictHostKeyChecking=yes")
        );
        assert!(
            launch
                .args
                .last()
                .unwrap()
                .ends_with(" lynx-setup install_interactive tmux")
        );
        assert!(interactive_invocation("-oBad", &[HostSetupPackage::Tmux]).is_err());
        assert!(interactive_invocation("lynx-box", &[HostSetupPackage::Tmux; 2]).is_err());
    }

    #[test]
    #[ignore = "requires a disposable authenticated SSH fixture without tmux in PATH"]
    fn vacant_ssh_host_reports_missing_tmux_before_registering_a_project() {
        let path = std::env::var("LYNX_REMOTE_SSH_FIXTURE").expect("fixture JSON path");
        let fixture: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let alias = fixture["hosts"]["alpha"]["alias"].as_str().unwrap();
        assert_eq!(alias, "lynx-fixture-alpha", "only test loopback hosts");
        let report = check(alias).expect("SSH setup helper runs before a project is configured");
        assert_eq!(report.git, RequirementState::Ready);
        assert_eq!(report.python3, RequirementState::Ready);
        assert_eq!(report.tmux, RequirementState::Missing);
        assert_eq!(report.result, HostSetupResult::Checked);

        // Git is already present: this exercises the exact interactive SSH
        // command and PTY setup without touching the machine's package manager.
        let terminals = RemoteTerminals::default();
        let (tx, rx) = std::sync::mpsc::channel();
        let session = open_interactive(
            &terminals,
            alias,
            &[HostSetupPackage::Git],
            80,
            24,
            move |e| tx.send(e).is_ok(),
        )
        .expect("the installation PTY does not need tmux");
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            match rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
                Ok(RemoteTerminalEvent::Data { seq, .. }) => terminals.ack(&session, seq).unwrap(),
                Ok(RemoteTerminalEvent::Exit { code }) => {
                    assert_eq!(code, Some(0));
                    break;
                }
                Err(error) => panic!("interactive install did not complete: {error}"),
            }
        }
    }
}
