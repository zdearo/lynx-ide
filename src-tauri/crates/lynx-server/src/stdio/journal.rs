//! Keeps unacknowledged mutation results across SSH processes. A started operation
//! with no recorded result after a host crash is never replayed.

use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::time::Duration;

use lynx_core::agents::hook_hub::HookHub;
use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::rpc::{FailureKind, Request, RpcFailure, dispatch};

const RETENTION: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, thiserror::Error)]
enum JournalError {
    #[error("remote RPC journal: {0}")]
    Io(#[from] io::Error),
    #[error("remote RPC journal: {0}")]
    Json(#[from] serde_json::Error),
    #[error(
        "The server cannot identify the outcome of an earlier attempt. Refresh the remote worktree before retrying."
    )]
    Uncertain,
    #[error("The remote request ID was reused for different arguments.")]
    Mismatch,
}

pub(super) struct Journal {
    pub(super) root: PathBuf,
    pub(super) id: Uuid,
}
pub(super) type Response = Result<Value, RpcFailure>;

impl Journal {
    pub(super) fn open() -> io::Result<Self> {
        let dir = match std::env::var_os("LYNX_SERVER_STATE_DIR") {
            Some(path) => PathBuf::from(path),
            None => std::env::current_exe()?.with_file_name("rpc-requests"),
        };
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        let metadata = dir.symlink_metadata()?;
        if !metadata.is_dir()
            || metadata.uid() != rustix::process::geteuid().as_raw()
            || metadata.mode() & 0o077 != 0
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the RPC journal must be private",
            ));
        }
        // Publish the replay scope atomically so overlapping connections see the same ID.
        let identity = dir.join("journal-id");
        if !identity.try_exists()? {
            let mut pending = tempfile::NamedTempFile::new_in(&dir)?;
            writeln!(pending, "{}", Uuid::new_v4())?;
            pending.as_file().sync_all()?;
            match pending.persist_noclobber(&identity) {
                Ok(_) => File::open(&dir)?.sync_all()?,
                Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.error),
            }
        }
        let id = fs::read_to_string(&identity)?
            .trim()
            .parse()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        for entry in fs::read_dir(&dir)?.flatten() {
            if entry.path() == identity {
                continue;
            }
            if entry
                .metadata()
                .and_then(|item| item.modified())
                .ok()
                .and_then(|modified| modified.elapsed().ok())
                .is_some_and(|age| age >= RETENTION)
            {
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(Self { root: dir, id })
    }

    pub(super) fn run(&self, id: Uuid, request: Request, hub: &HookHub) -> (Response, bool) {
        if !request.mutates() {
            return (dispatch::dispatch(request, hub), false);
        }
        match self.mutation(id, request, hub) {
            Ok(response) => (response, true),
            Err(error) => (
                Err(RpcFailure {
                    kind: FailureKind::Internal,
                    message: error.to_string(),
                }),
                false,
            ),
        }
    }

    fn mutation(
        &self,
        id: Uuid,
        request: Request,
        hub: &HookHub,
    ) -> Result<Response, JournalError> {
        let stem = id.simple().to_string();
        let record = self.root.join(format!("{stem}.request"));
        let reply = self.root.join(format!("{stem}.reply"));
        let mut lock = File::options()
            .create(true)
            .read(true)
            .append(true)
            .mode(0o600)
            .open(&record)?;
        rustix::fs::flock(&lock, rustix::fs::FlockOperation::LockExclusive)
            .map_err(io::Error::from)?;
        let fingerprint = format!("{:x}", Sha256::digest(serde_json::to_vec(&request)?));
        let existing = fs::read_to_string(&record)?;
        if !existing.is_empty() {
            if existing != fingerprint {
                return Err(JournalError::Mismatch);
            }
            let saved = match File::open(&reply) {
                Ok(saved) => saved,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Err(JournalError::Uncertain);
                }
                Err(error) => return Err(error.into()),
            };
            return Ok(serde_json::from_reader(saved)?);
        }

        lock.write_all(fingerprint.as_bytes())?;
        lock.sync_all()?;
        File::open(&self.root)?.sync_all()?;
        let result = dispatch::dispatch(request, hub);
        let pending = tempfile::NamedTempFile::new_in(&self.root)?;
        serde_json::to_writer(pending.as_file(), &result)?;
        pending.as_file().sync_all()?;
        pending.persist(&reply).map_err(|error| error.error)?;
        File::open(&self.root)?.sync_all()?;
        Ok(result)
    }

    pub(super) fn acknowledge(&self, id: Uuid) {
        let stem = id.simple();
        let _ = fs::remove_file(self.root.join(format!("{stem}.reply")));
        let _ = fs::remove_file(self.root.join(format!("{stem}.request")));
    }
}
