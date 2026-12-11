//! Fixed SSH operations for a canvas session. The registry identity never contains
//! a local path or a provider credential; only Create can send initial input.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{RemoteWorkspace, hosts::RemoteHost, legacy_ssh, ssh};

const SCRIPT: &str = include_str!("persistent_terminal.py");
const CONTROL: &str = concat!(
    include_str!("persistent_terminal.py"),
    "\n",
    include_str!("legacy_checkout.py")
);

/// The helper found no such tmux pane after trying to attach. SSH failures
/// use 255, and a deliberate detach from a live pane uses 42.
pub(crate) const NO_SESSION: i32 = 43;

#[derive(Clone)]
pub(crate) struct PersistentTerminal {
    alias: String,
    socket: String,
    checkout: legacy_ssh::RemoteCheckout,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum ControlReply {
    Ok(bool),
    Refused(String),
    Uncertain(String),
}

pub(crate) enum CreateFailure {
    Refused(String),
    Uncertain(String),
}

impl CreateFailure {
    fn message(self) -> String {
        match self {
            Self::Refused(message) | Self::Uncertain(message) => message,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Request<'a> {
    operation: &'static str,
    action: &'static str,
    checkout: &'a legacy_ssh::RemoteCheckout,
    socket: &'a str,
    name: &'a str,
    cols: u16,
    rows: u16,
    command: Option<&'a str>,
}

impl PersistentTerminal {
    pub fn new(host: &RemoteHost, saved: &RemoteWorkspace, id: &str) -> Result<Self, String> {
        let mut digest = Sha256::new();
        let mut socket = String::new();
        for (index, field) in [&host.id, &saved.id, id].into_iter().enumerate() {
            let parsed = Uuid::parse_str(field).map_err(|_| "Invalid SSH terminal identity.")?;
            if parsed.hyphenated().to_string() != field {
                return Err("Invalid SSH terminal identity.".into());
            }
            if index == 0 {
                socket = format!("lynx-canvas-{}", parsed.simple());
            }
            digest.update(parsed.as_bytes());
        }
        Ok(Self {
            alias: host.alias.clone(),
            socket,
            checkout: saved.checkout.clone(),
            name: format!("lynx-{:x}", digest.finalize()),
        })
    }

    pub fn create(&self, cols: u16, rows: u16, command: Option<&str>) -> Result<(), CreateFailure> {
        self.control("create", cols, rows, command).map(|_| ())
    }

    pub fn exists(&self) -> Result<bool, String> {
        self.control("exists", 0, 0, None)
            .map_err(CreateFailure::message)
    }

    pub fn close(&self) -> Result<(), String> {
        self.control("close", 0, 0, None)
            .map(|_| ())
            .map_err(CreateFailure::message)
    }

    fn control(
        &self,
        action: &'static str,
        cols: u16,
        rows: u16,
        command: Option<&str>,
    ) -> Result<bool, CreateFailure> {
        let request = Request {
            operation: "persistentTerminal",
            action,
            checkout: &self.checkout,
            socket: &self.socket,
            name: &self.name,
            cols,
            rows,
            command,
        };
        let mut ssh = ssh::command(&self.alias).map_err(CreateFailure::Refused)?;
        ssh.args(["-o", "ClearAllForwardings=yes"]);
        crate::terminal::ssh_workspace::configure_process(&mut ssh);
        match legacy_ssh::request_on(ssh, &self.alias, CONTROL, &request, Duration::from_secs(15))
            .map_err(CreateFailure::Uncertain)?
        {
            ControlReply::Ok(value) => Ok(value),
            ControlReply::Refused(error) => Err(CreateFailure::Refused(error)),
            ControlReply::Uncertain(error) => Err(CreateFailure::Uncertain(error)),
        }
    }

    pub fn attach(&self) -> Result<legacy_ssh::RemoteTerminalInvocation, String> {
        // No login command or checkout path is carried by Attach. The exact
        // tmux identity was already bound on creation and was never reused.
        let mut command = ssh::command(&self.alias)?;
        let remote = format!(
            "exec python3 -I -u -c {} --lynx-attach {} {}",
            shell_word(&format!(
                "{SCRIPT}\nimport sys\nif len(sys.argv) == 4 and sys.argv[1] == '--lynx-attach':\n    persistent_terminal_attach(sys.argv[2], sys.argv[3])"
            )),
            shell_word(&self.socket),
            shell_word(&self.name)
        );
        command.args([
            "-o",
            "ClearAllForwardings=yes",
            "-tt",
            "--",
            &self.alias,
            &remote,
        ]);
        Ok(legacy_ssh::RemoteTerminalInvocation {
            executable: command
                .get_program()
                .to_str()
                .ok_or("The local SSH executable path is not UTF-8.")?
                .to_owned(),
            args: command
                .get_args()
                .map(|arg| {
                    arg.to_str()
                        .map(str::to_owned)
                        .ok_or("Invalid UTF-8 SSH option.")
                })
                .collect::<Result<_, _>>()?,
        })
    }
}

// OpenSSH sends its command as a single string to the host's login shell.
fn shell_word(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}
