//! Noninteractive OpenSSH connections using the user's existing config and verified host keys.

use crate::git::git_command::hide_console_window;
use crate::process::app_image_environment::clean_command;
use std::env;
use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

// Used by OpenSSH locally: enough for host keys, the account's SSH config and
// the local auth agent. A user's SendEnv wildcard cannot export app/provider
// tokens because they are absent from the client process to begin with.
const CLIENT_ENVIRONMENT: &[&str] = &[
    "HOME",
    "PATH",
    "USER",
    "LOGNAME",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "SYSTEMROOT",
    "WINDIR",
    "PROGRAMDATA",
    "LOCALAPPDATA",
    "APPDATA",
    "SSH_AUTH_SOCK",
    "TMP",
    "TEMP",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
];

const CONNECT_TIMEOUT_SECONDS: &str = "ConnectTimeout=6";
const PROBE_TIMEOUT: Duration = Duration::from_secs(12);
const PROBE_POLL: Duration = Duration::from_millis(25);
const PROBE_MAX_STDERR: usize = 4096;

/// An OpenSSH Host alias or hostname, not an option, URI, user@host or port.
pub fn valid_alias(alias: &str) -> bool {
    let bytes = alias.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 253
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

/// Callers append operation flags, then the same validated alias, then any remote command.
pub fn command(alias: &str) -> Result<Command, String> {
    command_with(alias, &[])
}

/// OpenSSH keeps the first value it sees for an option, so `overrides` win over the defaults.
pub(super) fn command_with(alias: &str, overrides: &[&str]) -> Result<Command, String> {
    if !valid_alias(alias) {
        return Err(
            "Enter a plain SSH host alias (letters, digits, dots, underscores or hyphens)".into(),
        );
    }

    let mut command = Command::new(if cfg!(windows) { "ssh.exe" } else { "ssh" });
    command.env_clear();
    for name in CLIENT_ENVIRONMENT {
        if let Some(value) = env::var_os(name) {
            command.env(name, value);
        }
    }
    // AppImage may scrub its packaged paths from PATH, but its cleanup cannot
    // add arbitrary environment keys back to the client.
    let mut cleanup = Command::new("ssh");
    clean_command(&mut cleanup);
    for (name, value) in cleanup.get_envs() {
        if CLIENT_ENVIRONMENT.iter().any(|allowed| name == *allowed) {
            if let Some(value) = value {
                command.env(name, value);
            } else {
                command.env_remove(name);
            }
        }
    }
    hide_console_window(&mut command);
    command
        .env("SSH_ASKPASS_REQUIRE", "never")
        .stdin(Stdio::null());
    for option in overrides {
        command.args(["-o", option]);
    }
    for option in [
        "BatchMode=yes",
        "StrictHostKeyChecking=yes",
        "UpdateHostKeys=no",
        "NumberOfPasswordPrompts=0",
        "ForwardAgent=no",
        "ForwardX11=no",
        "GSSAPIDelegateCredentials=no",
        "PermitLocalCommand=no",
        "RemoteCommand=none",
        "ControlMaster=no",
        "ControlPath=none",
        "IgnoreUnknown=ForkAfterAuthentication",
        "ForkAfterAuthentication=no",
        "GatewayPorts=no",
        "Tunnel=no",
        "RequestTTY=no",
        "EscapeChar=none",
        "ConnectionAttempts=1",
        CONNECT_TIMEOUT_SECONDS,
        "ServerAliveInterval=10",
        "ServerAliveCountMax=2",
    ] {
        command.args(["-o", option]);
    }
    Ok(command)
}

/// Checks authentication and the remote shell without touching the project or starting a service.
pub fn probe(alias: &str) -> Result<(), String> {
    let mut command = command(alias)?;
    command.args(["-o", "ClearAllForwardings=yes", "--", alias, "true"]);
    run_probe(&mut command, PROBE_TIMEOUT)
}

fn run_probe(command: &mut Command, timeout: Duration) -> Result<(), String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                "OpenSSH client was not found. Install OpenSSH and make ssh available on PATH"
                    .into()
            } else {
                format!("Could not start OpenSSH: {error}")
            }
        })?;
    let stderr = child.stderr.take();
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let output = stderr.map(drain_prefix).unwrap_or_default();
        let _ = sender.send(output);
    });

    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                let stderr = receiver
                    .recv_timeout(
                        deadline
                            .saturating_duration_since(Instant::now())
                            .min(PROBE_POLL),
                    )
                    .unwrap_or_default();
                return Err(probe_failure(
                    &String::from_utf8_lossy(&stderr),
                    &status.to_string(),
                ));
            }
            Ok(None) if Instant::now() < deadline => thread::sleep(PROBE_POLL),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(match result {
                    Err(error) => format!("Could not check the SSH connection: {error}"),
                    _ => "SSH connection check timed out".into(),
                });
            }
        }
    }
}

fn drain_prefix(mut input: impl Read) -> Vec<u8> {
    let mut output = Vec::new();
    let mut buffer = [0; 4096];
    while let Ok(read) = input.read(&mut buffer) {
        if read == 0 {
            break;
        }
        output.extend_from_slice(&buffer[..read.min(PROBE_MAX_STDERR - output.len())]);
    }
    output
}

pub(super) fn probe_failure(stderr: &str, status: &str) -> String {
    if stderr.contains("REMOTE HOST IDENTIFICATION HAS CHANGED") {
        return "The SSH host key changed. Verify its fingerprint outside Lynx before reconnecting"
            .into();
    }
    if stderr.contains("Host key verification failed") {
        return "The SSH host key isn't trusted. Verify its fingerprint and connect once in your terminal before testing here".into();
    }
    if stderr.contains("Permission denied") {
        return "SSH authentication failed. Check that the host has your public key and your SSH key or agent is ready".into();
    }
    let detail: String = stderr
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .chars()
        .filter(|character| !character.is_control())
        .take(300)
        .collect();
    if detail.is_empty() {
        format!("SSH connection check failed ({status})")
    } else {
        format!("SSH connection check failed: {detail}")
    }
}

/// SSH sends one remote command string to the login shell, not a remote argv. Quote each argument
/// independently. File content does not go in the shell command, even when it would fit.
pub(super) fn shell_word(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_plain_names_not_flags_or_connection_strings() {
        for alias in [
            "pc",
            "pc-2",
            "LINUX_PC",
            "192.168.1.12",
            "build.example.org",
        ] {
            assert!(valid_alias(alias), "{alias}");
        }
        for alias in [
            "",
            "-oProxyCommand=x",
            "ssh://build",
            "alice@build",
            "build:2222",
            "build foo",
            "build\n",
            "build;false",
            "b*",
            "müchen",
            "[::1]",
        ] {
            assert!(command(alias).is_err(), "{alias}");
        }
        assert!(!valid_alias(&"a".repeat(254)));
    }

    #[test]
    fn client_is_noninteractive_without_weakening_host_keys_or_sharing_sessions() {
        let command = command("build-pc").unwrap();
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_str().unwrap())
            .collect();
        assert!(!args.contains(&"build-pc"));
        for option in [
            "BatchMode=yes",
            "StrictHostKeyChecking=yes",
            "ForwardAgent=no",
            "ForwardX11=no",
            "GSSAPIDelegateCredentials=no",
            "ControlMaster=no",
            "ControlPath=none",
            "PermitLocalCommand=no",
            "RemoteCommand=none",
            "ForkAfterAuthentication=no",
            "GatewayPorts=no",
            "ConnectionAttempts=1",
            CONNECT_TIMEOUT_SECONDS,
        ] {
            assert!(
                args.windows(2).any(|pair| pair == ["-o", option]),
                "{option}"
            );
        }
        assert!(
            !args
                .iter()
                .any(|arg| arg.starts_with("UserKnownHostsFile="))
        );
    }

    #[test]
    fn ssh_only_inherits_transport_environment() {
        let cmd = command("build-pc").unwrap();
        for (name, _) in cmd.get_envs() {
            assert!(
                name == "SSH_ASKPASS_REQUIRE" || CLIENT_ENVIRONMENT.iter().any(|key| name == *key)
            );
        }
        assert!(
            !CLIENT_ENVIRONMENT
                .iter()
                .any(|name| name.starts_with("LYNX_")
                    || name.ends_with("_KEY")
                    || name.ends_with("_TOKEN"))
        );
    }

    #[test]
    fn diagnostic_explains_which_ssh_prerequisite_failed() {
        assert!(probe_failure("Host key verification failed.", "255").contains("fingerprint"));
        assert!(probe_failure("REMOTE HOST IDENTIFICATION HAS CHANGED", "255").contains("changed"));
        assert!(
            probe_failure("foo: Permission denied (publickey).", "255").contains("authentication")
        );
        assert!(
            probe_failure(
                "ssh: connect to host pc port 22: Connection refused\nsecond line",
                "255"
            )
            .ends_with("Connection refused")
        );
        assert_eq!(
            drain_prefix(io::repeat(b'x').take(16_384)).len(),
            PROBE_MAX_STDERR
        );
    }

    #[cfg(unix)]
    #[test]
    fn check_waits_for_exit_and_stops_a_hanging_child() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "echo 'test error' >&2; exit 1"]);
        assert!(
            run_probe(&mut command, Duration::from_secs(2))
                .unwrap_err()
                .contains("test error")
        );
        let mut command = Command::new("/bin/sleep");
        command.arg("20");
        let started = Instant::now();
        assert!(
            run_probe(&mut command, Duration::from_millis(150))
                .unwrap_err()
                .contains("timed out")
        );
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
