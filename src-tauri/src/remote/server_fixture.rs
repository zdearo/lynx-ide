//! Uses the built musl assets for the opt-in disposable SSH fixture tests.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use lynx_server::rpc::{Operation, RemoteCheckout, Request};
use serde::de::DeserializeOwned;

use super::{RemoteState, hosts::RemoteHost, server_connection::Servers};

fn resources() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("fixture-resources")
}

fn servers() -> &'static Servers {
    static SERVERS: OnceLock<Servers> = OnceLock::new();
    SERVERS.get_or_init(|| Servers::new(resources()))
}

pub(super) fn state(profile: &Path) -> RemoteState {
    let database = crate::persistence::AppDatabase::open(&profile.join("app.db")).unwrap();
    RemoteState::new(profile.to_path_buf(), Arc::new(database), resources())
}

pub(super) fn endpoint(
    host: &RemoteHost,
) -> Result<Arc<crate::remote::server_connection::Endpoint>, String> {
    servers().endpoint(host)
}

pub(super) fn inspect(host: &RemoteHost, path: &str) -> Result<RemoteCheckout, String> {
    servers()
        .endpoint(host)?
        .call(Request::Inspect {
            path: path.to_owned(),
        })
        .map_err(|error| error.to_string())
}

pub(super) fn call<T: DeserializeOwned>(
    host: &RemoteHost,
    checkout: &RemoteCheckout,
    operation: Operation,
) -> Result<T, String> {
    servers()
        .endpoint(host)?
        .call(Request::Worktree {
            checkout: checkout.clone(),
            operation,
        })
        .map_err(|error| error.to_string())
}

pub(super) fn worker_worktree(
    host: &RemoteHost,
    checkout: &RemoteCheckout,
    name: &str,
) -> Result<RemoteCheckout, String> {
    let path = Path::new(&checkout.path).parent().unwrap().join(name);
    call(
        host,
        checkout,
        Operation::CreateWorktree {
            path: path.to_str().unwrap().into(),
            branch: name.into(),
        },
    )
}
