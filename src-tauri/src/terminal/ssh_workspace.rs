//! Remote worktree terminals run in the host's PTY daemon, reached through the host's
//! lynx-server connection. The worktree key is their UI identity, not a path on this machine.

use std::sync::Arc;

use lynx_server::rpc::Request;
use portable_pty::CommandBuilder;

use crate::remote::RemoteState;
use crate::remote::server_connection::Endpoint;
use crate::workspace::worktree_target::WorktreeTarget;

use super::{Shell, TerminalError};

pub(super) enum LaunchTarget {
    Local(Shell),
    Ssh(RemoteTerminal),
}

impl LaunchTarget {
    pub fn shell_name(&self) -> &str {
        match self {
            Self::Local(shell) => &shell.program,
            Self::Ssh(_) => "ssh",
        }
    }
}

/// What a remote terminal needs: the connection to its host's server, and the folder on
/// that host it starts in.
#[derive(Clone)]
pub(super) struct RemoteTerminal {
    endpoint: Arc<Endpoint>,
    cwd: String,
}

impl RemoteTerminal {
    pub(super) fn endpoint(&self) -> &Arc<Endpoint> {
        &self.endpoint
    }

    pub(super) fn cwd(&self) -> &str {
        &self.cwd
    }

    /// Whether the host daemon still holds this session. Asking never starts one.
    pub(super) fn exists(&self, id: &str) -> Result<bool, String> {
        let ids: Vec<String> = self
            .endpoint
            .call(Request::TerminalList)
            .map_err(|error| error.to_string())?;
        Ok(ids.iter().any(|held| held == id))
    }

    /// Ends the session in the host daemon, so closing the card forgets it for good.
    pub(super) fn close(&self, id: &str) -> Result<(), String> {
        let _: serde_json::Value = self
            .endpoint
            .call(Request::TerminalKill {
                session: id.to_owned(),
            })
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

pub(super) fn resolve(
    remote: Option<&RemoteState>,
    key: &str,
    _id: &str,
    local_shell: impl FnOnce() -> Shell,
) -> Result<LaunchTarget, TerminalError> {
    match WorktreeTarget::from_key(remote, key, "SSH worktrees are not available")
        .map_err(TerminalError::Refused)?
    {
        WorktreeTarget::Local(_) => Ok(LaunchTarget::Local(local_shell())),
        WorktreeTarget::Remote(host, saved, _) => {
            let remote = remote.ok_or_else(|| {
                TerminalError::Refused("SSH worktrees are not available".to_owned())
            })?;
            let endpoint = remote.endpoint(&host).map_err(TerminalError::Refused)?;
            Ok(LaunchTarget::Ssh(RemoteTerminal {
                endpoint,
                cwd: saved.checkout.path,
            }))
        }
    }
}

/// Keep the client's ability to find SSH, its known_hosts/config, and the local
/// auth agent. No provider keys, hooks or arbitrary OpenSSH SendEnv variables.
const ALLOWED_ENV: &[&str] = &[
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
];

pub(crate) fn configure_client(command: &mut CommandBuilder) {
    crate::process::app_image_environment::clean_terminal(command);
    let present: Vec<_> = ALLOWED_ENV
        .iter()
        .filter_map(|&key| command.get_env(key).map(|value| (key, value.to_owned())))
        .collect();
    command.env_clear();
    for (key, value) in present {
        command.env(key, value);
    }
    command.env("SSH_ASKPASS_REQUIRE", "never");
    command.env("TERM", "xterm-256color");
}

#[cfg(unix)]
pub(crate) fn prepare_pty(master: &dyn portable_pty::MasterPty) -> Result<(), TerminalError> {
    use nix::sys::termios::{SetArg, SpecialCharacterIndices, tcgetattr, tcsetattr};
    use std::os::fd::BorrowedFd;

    let fd = master
        .as_raw_fd()
        .ok_or_else(|| TerminalError::Spawn("The SSH PTY has no Unix descriptor".to_owned()))?;
    // SAFETY: portable-pty owns the fd; this borrow does not outlive the master.
    let fd = unsafe { BorrowedFd::borrow_raw(fd) };
    let mut state =
        tcgetattr(fd).map_err(|error| std::io::Error::from_raw_os_error(error as i32))?;
    // Not raw: `ssh -tt` gives the host's terminal the modes it finds here, so a raw one left the
    // remote shell without echo or carriage returns. `ssh` makes this side raw by itself.
    // portable-pty sends "\n" + VEOF when dropping an ordinary Unix writer.
    // Closing an SSH transport must not inject input into a remote pane.
    state.control_chars[SpecialCharacterIndices::VEOF as usize] = 0;
    tcsetattr(fd, SetArg::TCSANOW, &state)
        .map_err(|error| std::io::Error::from_raw_os_error(error as i32))?;
    Ok(())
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
            assert!(
                resolve(None, key, "unexpected-local-launch", || panic!(
                    "must not resolve a local shell"
                ))
                .is_err()
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn transport_passes_normal_terminal_modes_on_and_does_not_synthesize_eof_on_drop() {
        use nix::sys::termios::{LocalFlags, OutputFlags, SpecialCharacterIndices};
        use portable_pty::{PtySize, native_pty_system};

        let pair = native_pty_system().openpty(PtySize::default()).unwrap();
        prepare_pty(&*pair.master).unwrap();
        let state = pair.master.get_termios().expect("SSH tty state");
        let local = (LocalFlags::ICANON | LocalFlags::ECHO).bits() as u64;
        assert_eq!(state.local_flags.bits() as u64 & local, local);
        let output = (OutputFlags::OPOST | OutputFlags::ONLCR).bits() as u64;
        assert_eq!(state.output_flags.bits() as u64 & output, output);
        assert_eq!(
            state.control_chars[SpecialCharacterIndices::VEOF as usize],
            0
        );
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
