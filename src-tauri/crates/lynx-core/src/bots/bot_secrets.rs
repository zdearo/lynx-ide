//! Keys the person gives one bot, such as an API token. Only the person writes them; the bot's
//! process gets them as environment variables.

use std::collections::BTreeMap;
use std::path::Path;
use std::{fs, io};

use crate::private_file;

pub const FILE: &str = "secrets.json";
const MAX_NAME: usize = 64;
const MAX_VALUE: usize = 4096;
/// Names that would change what runs instead of handing over a key.
const RESERVED: [&str; 7] = [
    "PATH",
    "HOME",
    "SHELL",
    "ENV",
    "BASH_ENV",
    "IFS",
    "NODE_OPTIONS",
];
const RESERVED_PREFIXES: [&str; 6] = ["LD_", "DYLD_", "LYNX_", "CLAUDE", "ANTHROPIC_", "GIT_"];

pub type Secrets = BTreeMap<String, String>;

pub fn read(bot_dir: &Path) -> Secrets {
    fs::read(bot_dir.join(FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn names(bot_dir: &Path) -> Vec<String> {
    read(bot_dir).into_keys().collect()
}

fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|first| first.is_ascii_uppercase())
        && bytes.all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
        && name.len() <= MAX_NAME
        && !RESERVED.contains(&name)
        && !RESERVED_PREFIXES
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

/// Saves `value` under `name`, or forgets the name when there is no value.
pub fn set(bot_dir: &Path, name: &str, value: Option<&str>) -> io::Result<Vec<String>> {
    let invalid = |message| io::Error::new(io::ErrorKind::InvalidInput, message);
    let mut secrets = read(bot_dir);
    match value {
        Some(value) => {
            if !valid_name(name) {
                return Err(invalid(
                    "use capital letters, digits and _, and not a system variable",
                ));
            }
            if value.is_empty() || value.len() > MAX_VALUE || value.contains('\0') {
                return Err(invalid("the value needs 1 to 4096 characters"));
            }
            secrets.insert(name.to_owned(), value.to_owned());
        }
        None => {
            secrets.remove(name);
        }
    }
    let text = serde_json::to_vec(&secrets).map_err(io::Error::other)?;
    private_file::write(&bot_dir.join(FILE), &text)?;
    Ok(secrets.into_keys().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_saved_listed_by_name_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            set(dir.path(), "APIFY_TOKEN", Some("abc")).unwrap(),
            ["APIFY_TOKEN"]
        );
        assert_eq!(read(dir.path())["APIFY_TOKEN"], "abc");
        assert!(set(dir.path(), "APIFY_TOKEN", None).unwrap().is_empty());
    }

    #[test]
    fn a_name_that_changes_what_runs_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "PATH",
            "LD_PRELOAD",
            "ANTHROPIC_API_KEY",
            "lower",
            "A B",
            "",
        ] {
            assert!(set(dir.path(), name, Some("x")).is_err(), "{name}");
        }
    }
}
