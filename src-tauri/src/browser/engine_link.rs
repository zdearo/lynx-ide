//! Which engine a page is on: the one on this computer, or the one of an SSH host. The service
//! speaks the same protocol to both; this sends each message to the right place.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use lynx_browser_protocol::frame_buffer::FrameError;
use lynx_browser_protocol::link::{HostLink, LinkError};
use lynx_browser_protocol::message::{PageId, ToHost};

use crate::remote::server_connection::Endpoint;

use super::remote_link::{REMOTE_SLOT, RemoteLink};

/// A worktree's place on another machine.
pub struct RemoteEngine {
    pub host_id: String,
    pub host_name: String,
    /// The worktree's folder on the host.
    pub path: String,
    pub endpoint: Arc<Endpoint>,
}

/// Says which worktrees live on a host.
pub trait RemoteEngines: Send + Sync + 'static {
    /// None for a worktree on this computer.
    fn resolve(&self, worktree_key: &str) -> Result<Option<RemoteEngine>, String>;

    /// The browser of a registered host itself, for the pages of its bots.
    fn host(&self, _host_id: &str) -> Result<Option<RemoteEngine>, String> {
        Ok(None)
    }

    /// The key of the worktree the host has at `path`, if it is open here.
    fn worktree_key(&self, host_id: &str, path: &str) -> Option<String>;
}

#[derive(Default)]
pub struct EngineLink {
    local: Mutex<Option<Arc<HostLink>>>,
    hosts: Mutex<HashMap<String, Arc<RemoteLink>>>,
    /// The pages that are on a host, by id.
    routes: Mutex<HashMap<PageId, (Arc<RemoteLink>, String)>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl EngineLink {
    pub fn local(&self) -> Option<Arc<HostLink>> {
        lock(&self.local).clone()
    }

    pub fn local_alive(&self) -> bool {
        self.local().is_some_and(|link| link.is_alive())
    }

    pub fn set_local(&self, link: Option<Arc<HostLink>>) {
        let old = std::mem::replace(&mut *lock(&self.local), link);
        // Dropping the last handle stops the process, so not under the lock.
        drop(old);
    }

    /// The link of a host, made the first time and again once its connection settings changed.
    pub fn host(&self, id: &str, make: impl FnOnce() -> Arc<RemoteLink>) -> Arc<RemoteLink> {
        let mut hosts = lock(&self.hosts);
        match hosts.get(id) {
            Some(link) if !link.is_closed() => Arc::clone(link),
            _ => {
                let link = make();
                hosts.insert(id.to_owned(), Arc::clone(&link));
                link
            }
        }
    }

    /// `page` will be on a host, which keeps it by `key`. Said before it is created.
    pub fn route(&self, page: PageId, link: Arc<RemoteLink>, key: String) {
        lock(&self.routes).insert(page, (link, key));
    }

    pub fn remote(&self, page: PageId) -> Option<Arc<RemoteLink>> {
        lock(&self.routes)
            .get(&page)
            .map(|(link, _)| Arc::clone(link))
    }

    pub fn unroute(&self, page: PageId) {
        lock(&self.routes).remove(&page);
    }

    /// Whether any engine, here or on a host, would get a command for `page`.
    pub fn reaches(&self, page: PageId) -> bool {
        lock(&self.local).is_some() || lock(&self.routes).contains_key(&page)
    }

    pub fn send(&self, message: &ToHost) -> Result<(), LinkError> {
        let page = match message {
            ToHost::CreatePage { page, .. }
            | ToHost::ClosePage { page }
            | ToHost::Page { page, .. } => Some(*page),
            ToHost::FrameDone { slot: REMOTE_SLOT } => return Ok(()),
            ToHost::FrameDone { .. } | ToHost::Shutdown => None,
        };
        let route = page.and_then(|page| lock(&self.routes).get(&page).cloned());
        if let Some((remote, key)) = route {
            if let ToHost::ClosePage { page } = message {
                self.unroute(*page);
            }
            return remote.send(message, &key);
        }
        self.local().ok_or(LinkError::Closed)?.send(message)
    }

    pub fn copy_frame(
        &self,
        page: PageId,
        slot: u8,
        width: u32,
        height: u32,
        out: &mut Vec<u8>,
    ) -> Result<(), LinkError> {
        if slot == REMOTE_SLOT {
            let remote = self.remote(page).ok_or(LinkError::Closed)?;
            return if remote.copy_frame(page, width, height, out) {
                Ok(())
            } else {
                Err(FrameError::BadSlot(usize::from(slot)).into())
            };
        }
        self.local()
            .ok_or(LinkError::Closed)?
            .copy_frame(slot, width, height, out)
    }

    /// Lets go of every host. Their pages stay there.
    pub fn disconnect_hosts(&self) {
        for (_, host) in std::mem::take(&mut *lock(&self.hosts)) {
            host.close();
        }
        lock(&self.routes).clear();
    }
}
