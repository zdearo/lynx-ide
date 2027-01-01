//! The person's `~/.ssh/config`: its host names as suggestions, and the block written for a
//! `user@address` they typed. Existing entries are never changed.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use specta::Type;

use super::ssh;

const MAX_INCLUDE_DEPTH: u8 = 4;
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

#[derive(Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SshAliasDraft {
    pub alias: String,
    /// Exactly what is appended to the config.
    pub block: String,
}

/// A machine the config names, with what its own block says of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SshHost {
    pub alias: String,
    pub hostname: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
}

pub(super) fn ssh_dir() -> Result<PathBuf, String> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .ok_or("The home directory is unknown.")?;
    Ok(PathBuf::from(home).join(".ssh"))
}

pub(super) fn hosts() -> Vec<SshHost> {
    let Ok(dir) = ssh_dir() else {
        return Vec::new();
    };
    let mut found = BTreeMap::new();
    read_hosts(&dir, &dir.join("config"), 0, &mut found);
    found.into_values().collect()
}

fn read_hosts(dir: &Path, file: &Path, depth: u8, found: &mut BTreeMap<String, SshHost>) {
    if fs::metadata(file).map_or(true, |meta| {
        !meta.is_file() || meta.len() > MAX_CONFIG_BYTES
    }) {
        return;
    }
    let Ok(text) = fs::read_to_string(file) else {
        return;
    };
    // The names of the `Host` block being read.
    let mut block: Vec<String> = Vec::new();
    for line in text.lines() {
        let mut words = line
            .split(|c: char| c.is_whitespace() || c == '=')
            .filter(|word| !word.is_empty())
            .map(|word| word.trim_matches('"'));
        let Some(keyword) = words.next() else {
            continue;
        };
        if keyword.eq_ignore_ascii_case("host") {
            // Patterns and negations name no single machine.
            block = words
                .take_while(|word| !word.starts_with('#'))
                .filter(|word| ssh::valid_alias(word))
                .map(str::to_owned)
                .collect();
            for alias in &block {
                found.entry(alias.clone()).or_insert_with(|| SshHost {
                    alias: alias.clone(),
                    ..SshHost::default()
                });
            }
        } else if keyword.eq_ignore_ascii_case("match") {
            block.clear();
        } else if keyword.eq_ignore_ascii_case("include") && depth < MAX_INCLUDE_DEPTH {
            for word in words {
                for path in included(dir, word) {
                    read_hosts(dir, &path, depth + 1, found);
                }
            }
        } else if let Some(value) = words.next() {
            for alias in &block {
                let Some(host) = found.get_mut(alias) else {
                    continue;
                };
                // Like OpenSSH, the first value said wins.
                if keyword.eq_ignore_ascii_case("hostname") {
                    host.hostname.get_or_insert_with(|| value.to_owned());
                } else if keyword.eq_ignore_ascii_case("user") {
                    host.user.get_or_insert_with(|| value.to_owned());
                } else if keyword.eq_ignore_ascii_case("port") {
                    host.port = host.port.or_else(|| value.parse().ok());
                }
            }
        }
    }
}

/// `Include` takes paths relative to `~/.ssh`, with `*` in the file name.
fn included(dir: &Path, pattern: &str) -> Vec<PathBuf> {
    let path = match pattern.strip_prefix("~/") {
        Some(rest) => dir.parent().unwrap_or(dir).join(rest),
        None => dir.join(pattern),
    };
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return Vec::new();
    };
    let Some((start, end)) = name.split_once('*') else {
        return vec![path];
    };
    let Some(entries) = path.parent().and_then(|parent| fs::read_dir(parent).ok()) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| {
            entry.file_name().to_str().is_some_and(|file| {
                file.len() >= start.len() + end.len()
                    && file.starts_with(start)
                    && file.ends_with(end)
            })
        })
        .map(|entry| entry.path())
        .collect()
}

/// The new entry for `user@address` or `user@address:port`.
pub(super) fn draft(target: &str, taken: &[String]) -> Result<SshAliasDraft, String> {
    const HINT: &str = "Type an SSH alias, or user@address (with :port if it is not 22).";
    let (user, rest) = target.trim().split_once('@').ok_or(HINT)?;
    let (address, port) = match rest.rsplit_once(':') {
        Some((address, port)) if !address.contains(':') => (
            address,
            Some(
                port.parse::<u16>()
                    .ok()
                    .filter(|port| *port > 0)
                    .ok_or(HINT)?,
            ),
        ),
        _ => (rest.trim_start_matches('[').trim_end_matches(']'), None),
    };
    let plain = |value: &str, extra: &str| {
        !value.is_empty()
            && !value.starts_with('-')
            && value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
    };
    if !plain(user, "._-") || !plain(address, "._-:") {
        return Err(HINT.to_owned());
    }
    let base: String = address.replace(':', "-");
    let base = base.trim_matches(['-', '.', '_']);
    let base = if base.is_empty() { "machine" } else { base };
    let free = |alias: &str| !taken.iter().any(|other| other.eq_ignore_ascii_case(alias));
    let alias = std::iter::once(base.to_owned())
        .chain((2..).map(|n| format!("{base}-{n}")))
        .find(|alias| free(alias))
        .ok_or(HINT)?;
    let port = port.map_or_else(String::new, |port| format!("    Port {port}\n"));
    Ok(SshAliasDraft {
        block: format!("Host {alias}\n    HostName {address}\n    User {user}\n{port}"),
        alias,
    })
}

pub(super) fn draft_for(target: &str) -> Result<SshAliasDraft, String> {
    let taken: Vec<String> = hosts().into_iter().map(|host| host.alias).collect();
    draft(target, &taken)
}

/// Appends the block `draft_for` showed. The draft is rebuilt here, so the screen writes nothing
/// of its own.
pub(super) fn add(target: &str) -> Result<String, String> {
    let draft = draft_for(target)?;
    append_private(&ssh_dir()?.join("config"), &format!("\n{}", draft.block))?;
    Ok(draft.alias)
}

pub(super) fn append_private(file: &Path, text: &str) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("Could not write {}: {error}", file.display());
    if let Some(dir) = file.parent() {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(dir).map_err(failed)?;
    }
    let mut options = fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(file)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_named_hosts_from_the_config_and_its_includes() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join(".ssh");
        fs::create_dir_all(dir.join("more")).unwrap();
        fs::write(
            dir.join("config"),
            "Include more/*.conf\nHost box backup !old *.lan # mine\n  HostName 10.0.0.2\n  User ada\n  Port 2222\nhost=pi\nHost *\n  User everyone\n",
        )
        .unwrap();
        fs::write(dir.join("more/work.conf"), "Host work\n").unwrap();
        let mut found = BTreeMap::new();
        read_hosts(&dir, &dir.join("config"), 0, &mut found);
        assert_eq!(
            found.keys().collect::<Vec<_>>(),
            ["backup", "box", "pi", "work"]
        );
        assert_eq!(
            found["box"],
            SshHost {
                alias: "box".into(),
                hostname: Some("10.0.0.2".into()),
                user: Some("ada".into()),
                port: Some(2222),
            }
        );
        // `Host *` names no machine, so it fills in none.
        assert_eq!(found["pi"].user, None);
    }

    #[test]
    fn drafts_an_alias_for_user_at_address_without_reusing_a_name() {
        let made = draft("ada@10.0.0.2:2222", &["10.0.0.2".into()]).unwrap();
        assert_eq!(made.alias, "10.0.0.2-2");
        assert_eq!(
            made.block,
            "Host 10.0.0.2-2\n    HostName 10.0.0.2\n    User ada\n    Port 2222\n"
        );
        assert!(ssh::valid_alias(
            &draft("ada@[fe80::1]", &[]).unwrap().alias
        ));
        for bad in [
            "box",
            "ada@",
            "@box",
            "ada@box:0",
            "ada@box\nProxyCommand x",
            "a b@box",
            "-o@box",
        ] {
            assert!(draft(bad, &[]).is_err(), "{bad}");
        }
    }
}
