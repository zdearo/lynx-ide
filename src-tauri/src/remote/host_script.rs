//! Runs a fixed script on a host with the PATH and account tokens its Lynx sessions get.
//! Secrets travel on stdin, never in the command line.

use std::process::Command;
use std::time::Duration;

use super::ssh_io::{RemoteTerminalInvocation, run_capped};
use super::{server_install, ssh};

/// What the agents' own installers add to PATH, plus the token Lynx keeps for Claude Code.
const PREPARE: &str = r#"PATH="$PATH:$HOME/.local/bin:$HOME/.opencode/bin"; export PATH
[ -r "$HOME/.lynx-server/accounts/claude-token" ] && CLAUDE_CODE_OAUTH_TOKEN=$(cat "$HOME/.lynx-server/accounts/claude-token") && export CLAUDE_CODE_OAUTH_TOKEN
"#;

/// The script runs in `sh`, under the account's own login shell so its PATH applies.
fn remote_command(script: &str) -> String {
    let inner = format!(
        "exec sh -c {}",
        ssh::shell_word(&format!("{PREPARE}{script}"))
    );
    let launch = format!(
        r#"case "$SHELL" in */bash|*/zsh) exec "$SHELL" -lic {inner};; *) exec "${{SHELL:-/bin/sh}}" -lc {inner};; esac"#,
        inner = ssh::shell_word(&inner),
    );
    format!("exec sh -c {}", ssh::shell_word(&launch))
}

pub(crate) fn command(alias: &str, script: &str) -> Result<Command, String> {
    server_install::server_command(alias, &remote_command(script), false)
}

/// Stdout of a script that succeeded; a failure says why SSH or the script stopped.
pub(super) fn run(
    alias: &str,
    script: &str,
    input: Vec<u8>,
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    let output = run_capped(&mut command(alias, script)?, input, timeout)?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    // 255 is ssh itself; anything else is the script, whose own words are not about signing in.
    Err(if output.status.code() == Some(255) {
        ssh::probe_failure(&stderr, &output.status.to_string())
    } else {
        script_failure(&stderr, &output.status.to_string())
    })
}

/// What a script said, without what a login shell says for lacking a terminal.
pub(crate) fn script_failure(stderr: &str, status: &str) -> String {
    stderr
        .lines()
        .map(str::trim)
        .find(|line| {
            !line.is_empty()
                && !line.contains("cannot set terminal process group")
                && !line.contains("no job control in this shell")
        })
        .map_or_else(
            || format!("The command failed on the host ({status})"),
            |line| line.chars().filter(|c| !c.is_control()).take(300).collect(),
        )
}

/// A script in a terminal the person sees and types into.
pub(super) fn terminal(alias: &str, script: &str) -> Result<RemoteTerminalInvocation, String> {
    let mut command = ssh::command(alias)?;
    command.args([
        "-o",
        "ClearAllForwardings=yes",
        "-tt",
        "-e",
        "none",
        "--",
        alias,
    ]);
    command.arg(remote_command(script));
    invocation(&command)
}

pub(super) fn invocation(command: &Command) -> Result<RemoteTerminalInvocation, String> {
    let utf8 = |arg: &std::ffi::OsStr| {
        arg.to_str()
            .map(str::to_owned)
            .ok_or_else(|| "The local SSH options are not UTF-8.".to_owned())
    };
    Ok(RemoteTerminalInvocation {
        executable: utf8(command.get_program())?,
        args: command.get_args().map(utf8).collect::<Result<_, _>>()?,
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_failed_script_speaks_for_itself() {
        assert_eq!(
            script_failure(
                "bash: cannot set terminal process group (-1)\nbash: no job control in this shell\nsh: claude: not found\n",
                "exit 127"
            ),
            "sh: claude: not found"
        );
    }

    #[test]
    fn the_nested_quoting_reaches_the_script_intact() {
        let home = tempfile::tempdir().unwrap();
        for shell in ["/bin/bash", "/bin/sh"] {
            let output = Command::new("/bin/sh")
                .arg("-c")
                .arg(remote_command(r#"printf '%s|%s' "it's" "$((1 + 1))""#))
                .env_clear()
                .env("HOME", home.path())
                .env("PATH", "/usr/bin:/bin")
                .env("SHELL", shell)
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&output.stdout), "it's|2", "{shell}");
        }
    }
}
