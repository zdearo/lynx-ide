//! Windows only, until named pipes are verified there: the hub writes its port and token to `hub.json`,
//! because a restarted app listens on a new port. shortcut: named pipe on Windows not verified, migrate later.

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::hook_hub::{FILE_ENV, PORT_ENV, TOKEN_ENV};
use super::hub_address::HubAddress;
use super::hub_link::Endpoint;
use crate::private_file;

#[derive(Serialize, Deserialize)]
struct Published {
    port: u16,
    token: String,
}

/// The file holds the hub's token, so it is written private to its owner.
pub fn publish(file: &Path, port: u16, token: &str) -> io::Result<()> {
    let published = Published {
        port,
        token: token.to_owned(),
    };
    private_file::write(file, serde_json::to_string(&published)?.as_bytes())
}

/// None when the file is missing or is not an address, so the caller falls back.
pub fn read(file: &Path) -> Option<HubAddress> {
    let published: Published = serde_json::from_str(&fs::read_to_string(file).ok()?).ok()?;
    Some(HubAddress {
        endpoint: Endpoint::Port(published.port),
        token: published.token,
    })
}

/// The address a hook relay or CLI call should use right now.
pub fn current() -> Option<HubAddress> {
    resolve(
        std::env::var_os(FILE_ENV).as_deref().map(Path::new),
        std::env::var(PORT_ENV).ok().as_deref(),
        std::env::var(TOKEN_ENV).ok().as_deref(),
    )
}

/// The file wins over the variables: they are what the session started with, the file is what the
/// app says now. Sessions from before the file existed only have the variables.
fn resolve(file: Option<&Path>, port: Option<&str>, token: Option<&str>) -> Option<HubAddress> {
    file.and_then(read).or_else(|| {
        Some(HubAddress {
            endpoint: Endpoint::Port(port?.parse().ok()?),
            token: token?.to_owned(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(port: u16, token: &str) -> HubAddress {
        HubAddress {
            endpoint: Endpoint::Port(port),
            token: token.to_owned(),
        }
    }

    #[test]
    fn a_published_address_reads_back() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("hub.json");

        publish(&file, 4021, "secret").expect("publish");

        assert_eq!(read(&file), Some(address(4021, "secret")));
    }

    #[test]
    fn a_missing_or_broken_file_reads_as_nothing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("hub.json");
        assert_eq!(read(&file), None);

        fs::write(&file, "not json").expect("write");
        assert_eq!(read(&file), None);

        fs::write(&file, r#"{"port":"high","token":"t"}"#).expect("write");
        assert_eq!(read(&file), None);
    }

    #[test]
    fn the_file_wins_over_the_variables_a_session_started_with() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("hub.json");
        publish(&file, 5000, "fresh").expect("publish");

        let found = resolve(Some(&file), Some("4000"), Some("stale"));

        assert_eq!(found, Some(address(5000, "fresh")));
    }

    #[test]
    fn the_variables_are_used_when_there_is_no_usable_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let missing = dir.path().join("hub.json");
        let expected = Some(address(4000, "from-env"));

        assert_eq!(resolve(None, Some("4000"), Some("from-env")), expected);
        assert_eq!(
            resolve(Some(&missing), Some("4000"), Some("from-env")),
            expected
        );
    }
}
