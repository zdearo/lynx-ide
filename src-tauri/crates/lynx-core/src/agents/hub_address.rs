//! Where the app's hub listens and the token that authorizes a call. On Unix both are fixed for the
//! app's home folder: the socket never moves and the token is kept in a private file, so a session
//! started before a restart still reaches the hub. Windows still reads its port from `hub_file`.

#[cfg(unix)]
use std::path::{Path, PathBuf};

#[cfg(all(windows, any(test, feature = "test-support")))]
use super::hook_hub::PORT_ENV;
#[cfg(unix)]
use super::hook_hub::SOCKET_ENV;
#[cfg(any(unix, test, feature = "test-support"))]
use super::hook_hub::TOKEN_ENV;
#[cfg(windows)]
use super::hub_file;
use super::hub_link::Endpoint;
#[cfg(unix)]
use crate::private_file;

/// The token's file in the app's home folder.
#[cfg(unix)]
pub const TOKEN_FILE: &str = "hub.token";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubAddress {
    pub endpoint: Endpoint,
    pub token: String,
}

/// The address a hook relay or CLI call should use. Read from the session's variables on Unix.
pub fn current() -> Option<HubAddress> {
    #[cfg(unix)]
    {
        from_variables(|name| std::env::var(name).ok())
    }
    #[cfg(windows)]
    {
        hub_file::current()
    }
}

/// The address a session's variables name. Empty values count as missing.
#[cfg(any(unix, test, feature = "test-support"))]
pub fn from_variables(find: impl Fn(&str) -> Option<String>) -> Option<HubAddress> {
    let token = find(TOKEN_ENV).filter(|token| !token.is_empty())?;
    #[cfg(unix)]
    let endpoint = Endpoint::Socket(PathBuf::from(find(SOCKET_ENV)?));
    #[cfg(windows)]
    let endpoint = Endpoint::Port(find(PORT_ENV)?.parse().ok()?);
    Some(HubAddress { endpoint, token })
}

/// The hub's token. Kept in the home folder, so it outlives a run: a session that started before a
/// restart still holds the token the folder names. A missing or empty file gets a new token.
/// shortcut: when the file cannot be written, the token is new every run and such sessions need a restart.
#[cfg(unix)]
pub fn token_for(home: &Path) -> String {
    let file = home.join(TOKEN_FILE);
    if let Some(token) = std::fs::read_to_string(&file)
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|token| !token.is_empty())
    {
        return token;
    }
    let token = uuid::Uuid::new_v4().to_string();
    if let Err(error) = private_file::write(&file, token.as_bytes()) {
        log::error!(
            "the hub token could not be saved, so agents need a restart after this run: {error}"
        );
    }
    token
}

/// Lets a test read the address a session was given, the same way a relay does.
#[cfg(any(test, feature = "test-support"))]
pub fn address_in(env: &[(String, String)]) -> HubAddress {
    from_variables(|name| {
        env.iter()
            .find(|(key, _)| key.as_str() == name)
            .map(|(_, value)| value.clone())
    })
    .expect("the session names a hub")
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;

    use super::*;

    fn lookup(pairs: &[(&str, &str)], name: &str) -> Option<String> {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_owned())
    }

    #[test]
    fn a_session_names_its_socket_and_token() {
        let found = from_variables(|name| {
            lookup(
                &[
                    (SOCKET_ENV, "/home/ada/.lynx/hub.sock"),
                    (TOKEN_ENV, "secret"),
                ],
                name,
            )
        });

        assert_eq!(
            found,
            Some(HubAddress {
                endpoint: Endpoint::Socket(PathBuf::from("/home/ada/.lynx/hub.sock")),
                token: "secret".to_owned(),
            })
        );
    }

    #[test]
    fn without_a_socket_or_a_token_there_is_no_address() {
        assert_eq!(
            from_variables(|name| lookup(&[(TOKEN_ENV, "t")], name)),
            None
        );
        assert_eq!(
            from_variables(|name| lookup(&[(SOCKET_ENV, "/s")], name)),
            None
        );
        assert_eq!(
            from_variables(|name| lookup(&[(SOCKET_ENV, "/s"), (TOKEN_ENV, "")], name)),
            None
        );
    }

    #[test]
    fn the_token_is_the_same_every_time_the_folder_is_opened() {
        let home = tempfile::tempdir().expect("temp dir");

        let first = token_for(home.path());
        let second = token_for(home.path());

        assert_eq!(first, second);
        assert_eq!(
            fs::read_to_string(home.path().join(TOKEN_FILE)).expect("file"),
            first
        );
    }

    #[test]
    fn the_token_file_is_only_for_its_owner() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().expect("temp dir");

        token_for(home.path());

        let mode = fs::metadata(home.path().join(TOKEN_FILE))
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn an_empty_token_file_gets_a_new_token() {
        let home = tempfile::tempdir().expect("temp dir");
        fs::write(home.path().join(TOKEN_FILE), "  \n").expect("write");

        let token = token_for(home.path());

        assert!(!token.is_empty());
        assert_eq!(token_for(home.path()), token);
    }
}
