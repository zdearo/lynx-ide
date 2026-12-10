//! The canvas runs a normal terminal session around an SSH transport. The
//! worktree key is its UI identity, not a path on the client.

use portable_pty::CommandBuilder;

use crate::remote::{RemoteState, project, workspace_view::worktree_id_for_key};

use super::{Shell, TerminalError};

pub(super) enum LaunchTarget {
    Local(Shell),
    Ssh(Shell),
}

impl LaunchTarget {
    pub fn shell(&self) -> &Shell {
        match self {
            Self::Local(shell) | Self::Ssh(shell) => shell,
        }
    }
}

pub(super) fn resolve(
    remote: Option<&RemoteState>,
    key: &str,
    local_shell: impl FnOnce() -> Shell,
) -> Result<LaunchTarget, TerminalError> {
    if worktree_id_for_key(key)
        .map_err(TerminalError::Refused)?
        .is_none()
    {
        return Ok(LaunchTarget::Local(local_shell()));
    }

    let (host, saved) = remote
        .ok_or_else(|| TerminalError::Refused("SSH worktrees are not available".to_owned()))?
        .workspace_for_key(key)
        .map_err(TerminalError::Refused)?
        .ok_or_else(|| TerminalError::Refused("The SSH worktree is not registered".to_owned()))?;
    let command = project::canvas_terminal_invocation(&host.alias, &saved.checkout)
        .map_err(TerminalError::Refused)?;
    Ok(LaunchTarget::Ssh(Shell {
        program: command.executable,
        args: command.args,
    }))
}

/// Keep the client's ability to find SSH, its known_hosts/config, and the local
/// auth agent. Don't inherit model tokens, app hook credentials or arbitrary
/// process variables, even on hosts which configure OpenSSH SendEnv patterns.
pub(super) fn configure_client(command: &mut CommandBuilder) {
    crate::process::app_image_environment::clean_terminal(command);
    let present: Vec<_> = [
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
        "SSH_AUTH_SOCK",
        "TMP",
        "TEMP",
        "TMPDIR",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
    ]
    .into_iter()
    .filter_map(|name| command.get_env(name).map(|value| (name, value.to_owned())))
    .collect();
    command.env_clear();
    for (name, value) in present {
        command.env(name, value);
    }
    command.env("SSH_ASKPASS_REQUIRE", "never");
    command.env("TERM", "xterm-256color");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_and_missing_ssh_worktrees_never_resolve_to_a_local_shell() {
        for key in [
            "lynx-ssh://",
            "lynx-ssh://../../etc",
            "lynx-ssh:/worktree",
            "lynx-ssh://6cd35743-6b47-4762-9df5-3928f7b1d346",
        ] {
            assert!(resolve(None, key, || panic!("must not resolve a local shell")).is_err());
        }
    }

    #[test]
    fn client_clears_app_and_provider_secrets() {
        let mut command = CommandBuilder::new("ssh");
        for key in [
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "LYNX_AGENT_TOKEN",
            "SSH_ASKPASS",
        ] {
            command.env(key, "not for the SSH host");
        }
        configure_client(&mut command);
        for key in [
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "LYNX_AGENT_TOKEN",
            "SSH_ASKPASS",
        ] {
            assert_eq!(command.get_env(key), None);
        }
        assert_eq!(
            command.get_env("SSH_ASKPASS_REQUIRE"),
            Some(std::ffi::OsStr::new("never"))
        );
    }
}
