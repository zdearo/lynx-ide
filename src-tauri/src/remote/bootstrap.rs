//! Managed, host-side acquisition of a project and its published Git base.
//! Only a validated source URL and branch information cross SSH, never local code or keys.

use std::path::Path;
use std::time::Duration;

use serde::Serialize;
use url::Url;

use super::project::{self, RemoteCheckout};
use crate::git::git_command::git;

const HELPER: &str = concat!(
    include_str!("bootstrap.py"),
    "\n",
    include_str!("project.py")
);
const NETWORK_TIMEOUT: Duration = Duration::from_secs(260);
const LOCAL_TIMEOUT: Duration = Duration::from_secs(10);
const BAD_ORIGIN: &str =
    "Choose a direct HTTPS or SSH Git origin, without a password, token, query, or fragment.";

#[derive(Serialize)]
#[serde(
    tag = "operation",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum BootstrapRequest<'a> {
    CloneProject {
        origin: &'a str,
    },
    BootstrapWorktree {
        origin: &'a str,
        published_base: &'a str,
        expected_base: Option<&'a str>,
        branch: &'a str,
    },
}

pub fn clone_project(alias: &str, url: &str) -> Result<RemoteCheckout, String> {
    let origin = validate_origin(url)?;
    project::request_with(
        alias,
        HELPER,
        &BootstrapRequest::CloneProject { origin },
        NETWORK_TIMEOUT,
    )
}

/// The app resolves the path from a registered local project before invoking this function.
/// A selected origin ref uses the published tip. A local branch uses its exact tip only if
/// that commit is reachable from the corresponding published branch.
pub fn create_worktree(
    alias: &str,
    registered_repo: &Path,
    base: &str,
    branch: &str,
) -> Result<RemoteCheckout, String> {
    let (origin, published_base, expected_base) = local_origin_and_base(registered_repo, base)?;
    validate_branch(registered_repo, branch)?;
    project::request_with(
        alias,
        HELPER,
        &BootstrapRequest::BootstrapWorktree {
            origin: &origin,
            published_base,
            expected_base: expected_base.as_deref(),
            branch,
        },
        NETWORK_TIMEOUT,
    )
}

fn local_origin_and_base<'a>(
    repo: &Path,
    base: &'a str,
) -> Result<(String, &'a str, Option<String>), String> {
    // Read the configured value, not the output of get-url (which applies insteadOf).
    // Never include stderr or the possibly credential-bearing raw value in an error.
    let raw = git(repo)
        .args(["config", "--local", "--null", "--get-all", "remote.origin.url"])
        .timeout(LOCAL_TIMEOUT)
        .run_bytes()
        .map_err(|_| "This project needs a Git remote named origin before it can be prepared on another machine.".to_owned())?;
    let raw = raw
        .strip_suffix(&[0])
        .filter(|value| !value.contains(&0))
        .and_then(|value| std::str::from_utf8(value).ok())
        .ok_or("The project must have exactly one Git origin URL.")?;
    let origin = validate_origin(raw)?.to_owned();
    let (published_base, use_remote_tip) = if let Some(name) = base
        .strip_prefix("refs/remotes/origin/")
        .or_else(|| base.strip_prefix("origin/"))
    {
        (name, true)
    } else {
        (base.strip_prefix("refs/heads/").unwrap_or(base), false)
    };

    if published_base == "HEAD" || published_base.starts_with("refs/") {
        return Err("Choose a named branch published on origin.".to_owned());
    }
    validate_branch(repo, published_base)?;

    let expected = if use_remote_tip {
        None
    } else {
        let refname = format!("refs/heads/{published_base}");
        let commit = git(repo)
            .args(["rev-parse", "--verify", "--quiet"])
            .arg(format!("{refname}^{{commit}}"))
            .timeout(LOCAL_TIMEOUT)
            .run()
            .map_err(|_| {
                "Choose a local branch published on origin, or select an origin branch directly."
                    .to_owned()
            })?;
        if !matches!(commit.len(), 40 | 64) || !commit.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err("The local branch did not resolve to a Git commit.".to_owned());
        }
        Some(commit)
    };
    Ok((origin, published_base, expected))
}

fn validate_branch(repo: &Path, value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 256
        || value.starts_with('-')
        || value.chars().any(char::is_control)
        || git(repo)
            .arg("check-ref-format")
            .arg(format!("refs/heads/{value}"))
            .timeout(LOCAL_TIMEOUT)
            .run()
            .is_err()
    {
        return Err("Choose a valid Git branch name.".to_owned());
    }
    Ok(())
}

fn simple_path(value: &str) -> bool {
    value.bytes().all(|byte| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'_' | b'-' | b'+' | b'~')
    }) && value.split('/').any(|part| !part.is_empty())
        && value.split('/').all(|part| !matches!(part, "." | ".."))
}

fn simple_user(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn simple_host(value: &str) -> bool {
    if let Some(ip) = value.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return ip.parse::<std::net::Ipv6Addr>().is_ok();
    }
    !value.starts_with('-')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        && value.bytes().any(|byte| byte.is_ascii_alphanumeric())
}

fn validate_origin(value: &str) -> Result<&str, String> {
    let invalid = || BAD_ORIGIN.to_owned();
    if value.len() > 2048
        || value.is_empty()
        || value.bytes().any(|ch| !ch.is_ascii_graphic())
        || value.contains(['\\', '%', '?', '#'])
    {
        return Err(invalid());
    }
    if value.starts_with("https://") || value.starts_with("ssh://") {
        let url = Url::parse(value).map_err(|_| invalid())?;
        let rest = value
            .split_once("://")
            .map(|(_, rest)| rest)
            .ok_or_else(invalid)?;
        let (authority, raw_path) = rest.split_once('/').ok_or_else(invalid)?;
        let host = url.host_str().ok_or_else(invalid)?;
        let (user, host_port) = match authority.split_once('@') {
            Some((user, rest)) => (Some(user), rest),
            None => (None, authority),
        };
        if authority.contains('@') && (url.scheme() != "ssh" || !user.is_some_and(simple_user))
            || url.password().is_some()
            || !simple_host(host)
            || host_port.is_empty()
            || host_port.starts_with('-')
            || host_port.ends_with(':')
            || url.port() == Some(0)
            || !simple_path(raw_path)
        {
            return Err(invalid());
        }
        return Ok(value);
    }

    // OpenSSH's common scp-style spelling, retained verbatim so relative paths
    // on self-hosted Git origins keep their meaning.
    let (destination, path) = value.split_once(':').ok_or_else(invalid)?;
    let (user, host) = destination.split_once('@').ok_or_else(invalid)?;
    if !simple_user(user) || !simple_host(host) || !simple_path(path) {
        return Err(invalid());
    }
    Ok(value)
}

#[cfg(all(test, unix))]
#[path = "bootstrap_tests.rs"]
mod tests;
