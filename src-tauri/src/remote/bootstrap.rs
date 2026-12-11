//! Managed, host-side acquisition of a project and its published Git base.
//! Only a validated source URL and branch information cross SSH, never local code or keys.

use std::path::Path;
use std::time::Duration;

use lynx_server::rpc::{RemoteCheckout, Request, validate_origin};

use super::server_connection::Endpoint;
use crate::git::git_command::git;

const LOCAL_TIMEOUT: Duration = Duration::from_secs(10);

pub fn create_worktree(
    endpoint: &Endpoint,
    registered_repo: &Path,
    base: &str,
    branch: &str,
) -> Result<RemoteCheckout, String> {
    let (origin, published_base, expected_base) = local_origin_and_base(registered_repo, base)?;
    validate_branch(registered_repo, branch)?;
    endpoint
        .call(Request::Bootstrap {
            origin,
            published_base: published_base.to_owned(),
            expected_base,
            branch: branch.to_owned(),
        })
        .map_err(|error| error.to_string())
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

#[cfg(all(test, unix))]
#[path = "bootstrap_tests.rs"]
mod tests;
