//! Built without the `history` feature: no disk, so the daemon runs with no history at all.

use std::path::Path;

use crate::message::{OutsideSession, PendingEvent};

pub type Result<T> = std::io::Result<T>;

fn disabled<T>() -> Result<T> {
    Err(std::io::Error::other("built without session history"))
}

pub struct History;

impl History {
    pub fn open(_dir: &Path) -> Result<Self> {
        disabled()
    }

    pub fn record_outside(&self, _id: &str, _cwd: &str, _program: &str) -> Result<()> {
        disabled()
    }

    pub fn outside(&self) -> Result<Vec<OutsideSession>> {
        disabled()
    }

    pub fn forget_outside(&self, _id: &str) -> Result<()> {
        disabled()
    }

    pub fn push_event(&self, _session: &str, _harness: &str, _payload: &str) -> Result<()> {
        disabled()
    }

    pub fn take_events(&self, _session: &str) -> Result<Vec<PendingEvent>> {
        disabled()
    }
}
