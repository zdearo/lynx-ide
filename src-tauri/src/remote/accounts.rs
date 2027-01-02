//! Copies of this computer's accounts on a machine, made only for what the person ticked. A
//! secret goes over SSH on stdin, lands as a 0600 file and is never logged. The host keeps a
//! marker per copy, so removing the machine deletes exactly those, and restores what was there.
//! shortcut: the markers are per host, not per desktop: removing it on one computer deletes the
//! copies every computer made there.

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use specta::Type;

use super::{host_script, ssh_io::run_capped};
use crate::process::app_image_environment::clean_command;

const TIMEOUT: Duration = Duration::from_secs(40);
const MAX_SECRET: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum Account {
    Claude,
    Codex,
    Github,
    Opencode,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AccountCopy {
    pub account: Account,
    /// Only for Claude Code: what `claude setup-token` printed.
    pub token: Option<String>,
}

/// Which accounts this computer has to offer.
pub(super) fn local() -> Vec<Account> {
    let mut found = Vec::new();
    if lynx_core::process::executable_path::on_path("claude") {
        found.push(Account::Claude);
    }
    if codex_auth().is_some_and(|file| file.is_file()) {
        found.push(Account::Codex);
    }
    if gh_token().is_ok() {
        found.push(Account::Github);
    }
    if opencode_auth().is_some_and(|file| file.is_file()) {
        found.push(Account::Opencode);
    }
    found
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

fn codex_auth() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| home().map(|home| home.join(".codex")))
        .map(|dir| dir.join("auth.json"))
}

fn opencode_auth() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| home().map(|home| home.join(".local").join("share")))
        .map(|dir| dir.join("opencode").join("auth.json"))
}

fn gh(args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("gh");
    clean_command(&mut command);
    command.args(args).env("GH_PROMPT_DISABLED", "1");
    let output = run_capped(&mut command, Vec::new(), TIMEOUT)?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if output.status.success() && !text.is_empty() {
        Ok(text)
    } else {
        Err("The GitHub CLI here is not signed in.".to_owned())
    }
}

fn gh_token() -> Result<String, String> {
    gh(&["auth", "token", "--hostname", "github.com"])
}

fn secret_file(file: Option<PathBuf>) -> Result<Vec<u8>, String> {
    let file = file.ok_or("The home directory is unknown.")?;
    let size = std::fs::metadata(&file)
        .map_err(|_| "There is no saved login on this computer.")?
        .len();
    if size > MAX_SECRET {
        return Err("The saved login is larger than expected.".to_owned());
    }
    std::fs::read(&file).map_err(|_| "Could not read the saved login.".to_owned())
}

/// Shared by every script: the marker folder, and writing a file once backed up.
const PRELUDE: &str = r#"umask 077
dir="$HOME/.lynx-server/accounts"
mkdir -p "$dir" || exit 1
chmod 700 "$dir"
codex_file="${CODEX_HOME:-$HOME/.codex}/auth.json"
opencode_file="${XDG_DATA_HOME:-$HOME/.local/share}/opencode/auth.json"
put() {
    mkdir -p "$(dirname "$1")" || return 1
    # The host's own login is set aside once, before Lynx first writes over it.
    if [ ! -e "$dir/$2" ] && [ -e "$1" ]; then cp -p "$1" "$1.before-lynx" || return 1; fi
    cat > "$1.lynx-new" && chmod 600 "$1.lynx-new" && mv "$1.lynx-new" "$1" && : > "$dir/$2"
}
restore() {
    [ -e "$dir/$2" ] || return 0
    if [ -e "$1.before-lynx" ]; then mv "$1.before-lynx" "$1"; else rm -f "$1"; fi && rm -f "$dir/$2"
}
"#;

/// The script that receives one account's secret on stdin.
fn receive(account: Account, login: &str) -> String {
    let body = match account {
        Account::Claude => {
            r#"cat > "$dir/claude-token" && chmod 600 "$dir/claude-token""#.to_owned()
        }
        Account::Codex => r#"put "$codex_file" codex"#.to_owned(),
        Account::Opencode => r#"put "$opencode_file" opencode"#.to_owned(),
        // An account the host already had signed in is left to the host.
        Account::Github => format!(
            r#"if gh auth token --hostname github.com --user {user} >/dev/null 2>&1; then cat >/dev/null
else gh auth login --hostname github.com --with-token >/dev/null 2>&1 && printf '%s' {user} > "$dir/gh" && gh auth setup-git >/dev/null 2>&1; fi"#,
            user = super::ssh::shell_word(login),
        ),
    };
    format!("{PRELUDE}{body}")
}

/// Copies what was ticked; returns those that did not make it.
pub(super) fn copy(alias: &str, copies: Vec<AccountCopy>) -> Result<Vec<Account>, String> {
    let mut failed = Vec::new();
    for AccountCopy { account, token } in copies {
        let mut login = String::new();
        let secret = match account {
            Account::Claude => token
                .map(|token| token.trim().to_owned())
                .filter(|token| is_claude_token(token))
                .map(String::into_bytes)
                .ok_or("That is not a token from claude setup-token.".to_owned()),
            Account::Codex => secret_file(codex_auth()),
            Account::Opencode => secret_file(opencode_auth()),
            Account::Github => gh(&["api", "user", "--jq", ".login"]).and_then(|user| {
                login = user;
                gh_token().map(String::into_bytes)
            }),
        };
        let sent = secret
            .and_then(|secret| host_script::run(alias, &receive(account, &login), secret, TIMEOUT));
        if sent.is_err() {
            failed.push(account);
        }
    }
    Ok(failed)
}

fn is_claude_token(token: &str) -> bool {
    token.starts_with("sk-ant-")
        && token.len() <= 512
        && token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

const REMOVE: &str = r#"
restore "$codex_file" codex || exit 1
restore "$opencode_file" opencode || exit 1
rm -f "$dir/claude-token" || exit 1
if [ -e "$dir/gh" ]; then
    gh auth logout --hostname github.com --user "$(cat "$dir/gh")" >/dev/null 2>&1
    rm -f "$dir/gh"
fi
"#;

/// Deletes every copy Lynx made on the host.
pub(super) fn remove(alias: &str) -> Result<(), String> {
    host_script::run(alias, &format!("{PRELUDE}{REMOVE}"), Vec::new(), TIMEOUT).map(|_| ())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn sh(home: &std::path::Path, script: &str, input: &str) {
        let output = run_capped(
            Command::new("/bin/sh")
                .args(["-c", script])
                .env_clear()
                .env("HOME", home)
                .env("PATH", "/usr/bin:/bin"),
            input.as_bytes().to_vec(),
            TIMEOUT,
        )
        .unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    #[test]
    fn copies_are_private_and_removing_them_restores_the_hosts_own_login() {
        let home = tempfile::tempdir().unwrap();
        let codex = home.path().join(".codex/auth.json");
        std::fs::create_dir_all(codex.parent().unwrap()).unwrap();
        std::fs::write(&codex, "host's own").unwrap();
        sh(home.path(), &receive(Account::Codex, ""), "mine");
        sh(home.path(), &receive(Account::Codex, ""), "mine again");
        sh(home.path(), &receive(Account::Opencode, ""), "keys");
        sh(home.path(), &receive(Account::Claude, ""), "sk-ant-oat01-x");
        let token = home.path().join(".lynx-server/accounts/claude-token");
        let keys = home.path().join(".local/share/opencode/auth.json");
        for file in [&codex, &token, &keys] {
            let mode = std::fs::metadata(file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{}", file.display());
        }
        sh(home.path(), &format!("{PRELUDE}{REMOVE}"), "");
        assert_eq!(std::fs::read_to_string(&codex).unwrap(), "host's own");
        assert!(!token.exists() && !keys.exists());
    }

    #[test]
    fn only_a_setup_token_is_accepted_for_claude() {
        assert!(is_claude_token("sk-ant-oat01-Ab_9-z"));
        assert!(!is_claude_token("sk-ant-oat01-a b"));
        assert!(!is_claude_token("hunter2"));
    }
}
