//! The canvas runs a normal terminal session around an SSH transport. The
//! worktree key is its UI identity, not a path on the client.

use std::process::Command;

use portable_pty::CommandBuilder;

use crate::remote::{
    RemoteState, persistent_terminal::PersistentTerminal, workspace_view::worktree_id_for_key,
};

use super::{Shell, TerminalError};

pub(super) enum LaunchTarget {
    Local(Shell),
    Ssh(PersistentTerminal),
}

impl LaunchTarget {
    pub fn shell_name(&self) -> &str {
        match self {
            Self::Local(shell) => &shell.program,
            Self::Ssh(_) => "ssh",
        }
    }
}

pub(super) fn resolve(
    remote: Option<&RemoteState>,
    key: &str,
    id: &str,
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
    PersistentTerminal::new(&host, &saved, id)
        .map(LaunchTarget::Ssh)
        .map_err(TerminalError::Refused)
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

pub(super) fn configure_client(command: &mut CommandBuilder) {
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

pub(crate) fn configure_process(command: &mut Command) {
    // ssh::command already applied AppImage cleanup. Its explicit removals
    // and replacements win over inherited environment values.
    let present: Vec<_> = ALLOWED_ENV
        .iter()
        .filter_map(|&key| {
            let value = command
                .get_envs()
                .find(|(name, _)| *name == std::ffi::OsStr::new(key))
                .map_or_else(
                    || std::env::var_os(key),
                    |(_, value)| value.map(ToOwned::to_owned),
                );
            value.map(|value| (key, value))
        })
        .collect();
    command
        .env_clear()
        .envs(present)
        .env("SSH_ASKPASS_REQUIRE", "never");
}

#[cfg(unix)]
pub(super) fn prepare_pty(master: &dyn portable_pty::MasterPty) -> Result<(), TerminalError> {
    use nix::sys::termios::{SetArg, SpecialCharacterIndices, cfmakeraw, tcgetattr, tcsetattr};
    use std::os::fd::BorrowedFd;

    let fd = master
        .as_raw_fd()
        .ok_or_else(|| TerminalError::Spawn("The SSH PTY has no Unix descriptor".to_owned()))?;
    // SAFETY: portable-pty owns the fd; this borrow does not outlive the master.
    let fd = unsafe { BorrowedFd::borrow_raw(fd) };
    let mut state =
        tcgetattr(fd).map_err(|error| std::io::Error::from_raw_os_error(error as i32))?;
    cfmakeraw(&mut state);
    // portable-pty sends "\n" + VEOF when dropping an ordinary Unix writer.
    // Closing an SSH transport must not inject input into a persistent remote pane.
    state.control_chars[SpecialCharacterIndices::VEOF as usize] = 0;
    // Keystrokes can be written just after attach starts, while OpenSSH is
    // still authenticating. Preserve queued data and prevent a cooked local
    // terminal from echoing or processing it before it reaches the host.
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
    fn transport_keeps_early_input_raw_and_does_not_synthesize_eof_on_drop() {
        use nix::sys::termios::{LocalFlags, SpecialCharacterIndices};
        use portable_pty::{PtySize, native_pty_system};

        let pair = native_pty_system().openpty(PtySize::default()).unwrap();
        prepare_pty(&*pair.master).unwrap();
        let state = pair.master.get_termios().expect("SSH tty state");
        // portable-pty's termios types and Lynx's direct nix dependency
        // use different crate versions. Verify identical POSIX bit values.
        assert_eq!(
            state.local_flags.bits() as u64 & (LocalFlags::ICANON | LocalFlags::ECHO).bits() as u64,
            0
        );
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
