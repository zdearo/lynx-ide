//! Projects uses the usual worktree rows and canvas. An SSH path here is only a
//! registered worktree identity; operations must resolve it before touching a filesystem.

use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use crate::terminal::terminal_manager::TerminalManager;
use crate::workspace::workspace_models::{Repo, WorktreeDestination, WorktreeInfo};

use super::{RemoteState, RemoteWorkspace, hosts::RemoteHost};
use lynx_server::bot_rpc::HostProject;

pub(crate) use lynx_core::orchestration::WORKTREE_PREFIX;
pub(crate) const PROJECT_PREFIX: &str = "lynx-ssh-project:";

pub(crate) use lynx_core::orchestration::worktree_id_for_key;

/// Prevent forgetting the checkout between checking its identity and
/// registering a terminal. The registry mutex is not held during SSH I/O.
pub(crate) struct SshTerminalReservation<'a> {
    state: &'a RemoteState,
    id: String,
}

impl Drop for SshTerminalReservation<'_> {
    fn drop(&mut self) {
        if let Ok(mut pending) = self.state.terminal_starts.lock()
            && let Some(count) = pending.get_mut(&self.id)
        {
            if *count > 1 {
                *count -= 1;
            } else {
                pending.remove(&self.id);
            }
        }
    }
}

impl RemoteState {
    pub(crate) fn reserve_ssh_terminal(
        &self,
        key: &str,
    ) -> Result<SshTerminalReservation<'_>, String> {
        let id = worktree_id_for_key(key)?
            .ok_or("A registered SSH worktree is required")?
            .to_owned();
        let _gate = self
            .registry
            .lock()
            .map_err(|_| "Remote registry is unavailable")?;
        self.workspace(&id)?;
        let mut pending = self
            .terminal_starts
            .lock()
            .map_err(|_| "SSH terminal state is unavailable")?;
        *pending.entry(id.clone()).or_default() += 1;
        Ok(SshTerminalReservation { state: self, id })
    }

    fn ensure_can_forget(&self, id: &str, terminals: &TerminalManager) -> Result<(), String> {
        let starting = self
            .terminal_starts
            .lock()
            .map_err(|_| "SSH terminal state is unavailable")?
            .contains_key(id);
        let key = format!("{WORKTREE_PREFIX}{id}");
        if starting || terminals.has_open_ssh_in(&key) {
            return Err("Close the SSH terminals before forgetting this checkout.".to_owned());
        }
        Ok(())
    }

    pub(crate) fn workspace_for_key(
        &self,
        key: &str,
    ) -> Result<Option<(RemoteHost, RemoteWorkspace)>, String> {
        let Some(id) = worktree_id_for_key(key)? else {
            return Ok(None);
        };
        self.workspace(id).map(Some)
    }

    /// The projects registered on `host`, as its bots delegate to them: one per repository.
    pub(crate) fn projects_on(&self, host: &str) -> Result<Vec<HostProject>, String> {
        let mut seen = std::collections::HashSet::new();
        Ok(self
            .checkouts()?
            .into_iter()
            .filter(|entry| entry.host_id == host)
            .filter(|entry| seen.insert(entry.checkout.git_common_dir.clone()))
            .map(|entry| HostProject {
                id: entry
                    .linked_repo_id
                    .clone()
                    .unwrap_or_else(|| imported_repo_id(&entry)),
                name: entry.display_name.clone().unwrap_or_else(|| {
                    let folder = entry.checkout.path.trim_end_matches('/').rsplit('/').next();
                    folder.unwrap_or_default().to_owned()
                }),
                path: entry.checkout.path,
            })
            .collect())
    }

    pub(crate) fn project_id_for_worktree(
        &self,
        key: &str,
        local: &[Repo],
    ) -> Result<Option<String>, String> {
        let Some((_, entry)) = self.workspace_for_key(key)? else {
            return Ok(None);
        };
        Ok(Some(
            entry
                .linked_repo_id
                .clone()
                .filter(|id| local.iter().any(|repo| repo.id == *id))
                .unwrap_or_else(|| imported_repo_id(&entry)),
        ))
    }

    pub(crate) fn create_worker_worktree(
        &self,
        host: &RemoteHost,
        source: RemoteWorkspace,
        name: &str,
    ) -> Result<RemoteWorkspace, String> {
        if self.checkouts()?.len() >= super::MAX_CHECKOUTS {
            return Err(
                "Remove an SSH checkout before starting a worker in a new worktree.".to_owned(),
            );
        }
        let name_ok = name.strip_prefix("lynx-task-").is_some_and(|hex| {
            hex.len() == 8
                && hex
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        });
        if !name_ok {
            return Err("Invalid worker branch.".to_owned());
        }
        let (parent, _) = source
            .checkout
            .path
            .rsplit_once('/')
            .ok_or("The remote worktree has no parent folder.")?;
        let checkout = self
            .endpoint(host)?
            .call(lynx_server::rpc::Request::Worktree {
                checkout: source.checkout.clone(),
                operation: lynx_server::rpc::Operation::CreateWorktree {
                    path: format!("{parent}/{name}"),
                    branch: name.to_owned(),
                },
            })
            .map_err(|error| error.to_string())?;
        self.remember_related(host, checkout, source)
    }

    pub(crate) fn projects_view(&self, local: &[Repo]) -> Result<RemoteProjectsView, String> {
        let _gate = self
            .registry
            .lock()
            .map_err(|_| "Remote registry is unavailable")?;
        let hosts = self
            .hosts
            .list()?
            .into_iter()
            .map(|entry| (entry.id.clone(), entry))
            .collect::<BTreeMap<_, _>>();
        let ids = local
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<BTreeSet<_>>();
        Ok(project_catalog(self.checkouts()?, &hosts, &ids))
    }

    pub(crate) fn forget_project(
        &self,
        repo_id: &str,
        local: &[Repo],
        terminals: &TerminalManager,
    ) -> Result<(), String> {
        let _gate = self
            .registry
            .lock()
            .map_err(|_| "Remote registry is unavailable")?;
        let mut list = self.checkouts()?;
        let mut removed = Vec::new();
        list.retain(|workspace| {
            if !matches_imported_project(workspace, repo_id, local) {
                return true;
            }
            removed.push(workspace.id.clone());
            false
        });
        if removed.is_empty() {
            return Err("That SSH project is no longer registered".to_owned());
        }
        for id in &removed {
            self.ensure_can_forget(id, terminals)?;
        }
        self.store_checkouts(list)?;
        for id in removed {
            self.terminals.close_workspace(&id);
        }
        Ok(())
    }

    pub(crate) fn move_project(
        &self,
        repo_id: &str,
        folder_id: Option<String>,
        local: &[Repo],
    ) -> Result<(), String> {
        let _gate = self
            .registry
            .lock()
            .map_err(|_| "Remote registry is unavailable")?;
        let mut list = self.checkouts()?;
        let mut found = false;
        for workspace in &mut list {
            if matches_imported_project(workspace, repo_id, local) {
                workspace.scope_id = folder_id.clone();
                workspace.linked_repo_id = None;
                found = true;
            }
        }
        if !found {
            return Err("That SSH project is no longer registered".to_owned());
        }
        self.store_checkouts(list)
    }

    pub(crate) fn forget_worktree_key(
        &self,
        id: &str,
        terminals: &TerminalManager,
    ) -> Result<bool, String> {
        let _gate = self
            .registry
            .lock()
            .map_err(|_| "Remote registry is unavailable")?;
        let mut list = self.checkouts()?;
        let before = list.len();
        list.retain(|entry| entry.id != id);
        if list.len() == before {
            return Ok(false);
        }
        self.ensure_can_forget(id, terminals)?;
        self.store_checkouts(list)?;
        self.terminals.close_workspace(id);
        Ok(true)
    }
}

#[derive(Default)]
pub(crate) struct RemoteProjectsView {
    pub(crate) repos: Vec<Repo>,
    pub(crate) worktrees: BTreeMap<String, Vec<WorktreeInfo>>,
}

fn matches_imported_project(entry: &RemoteWorkspace, repo_id: &str, local: &[Repo]) -> bool {
    imported_repo_id(entry) == repo_id
        && !entry
            .linked_repo_id
            .as_ref()
            .is_some_and(|id| local.iter().any(|repo| &repo.id == id))
}

fn imported_repo_id(workspace: &RemoteWorkspace) -> String {
    let identity = format!(
        "lynx/ssh/projects/{}/{}",
        workspace.host_id, workspace.checkout.git_identity
    );
    format!(
        "{PROJECT_PREFIX}{}",
        Uuid::new_v5(&Uuid::NAMESPACE_URL, identity.as_bytes())
    )
}

fn project_catalog(
    workspaces: Vec<RemoteWorkspace>,
    hosts: &BTreeMap<String, RemoteHost>,
    local_ids: &BTreeSet<&str>,
) -> RemoteProjectsView {
    let mut result = RemoteProjectsView::default();
    for workspace in workspaces {
        let Some(host) = hosts.get(&workspace.host_id) else {
            continue;
        };
        let local = workspace
            .linked_repo_id
            .as_deref()
            .filter(|id| local_ids.contains(id));
        let repo_id = local
            .map(str::to_owned)
            .unwrap_or_else(|| imported_repo_id(&workspace));
        let own = result.worktrees.entry(repo_id.clone()).or_default();
        let worktree = info(&workspace, host, local.is_none() && own.is_empty());
        if worktree.is_main {
            result.repos.push(Repo {
                id: repo_id,
                name: workspace
                    .display_name
                    .clone()
                    .unwrap_or_else(|| worktree.name.clone()),
                path: worktree.path.clone(),
                folder_id: workspace.scope_id.clone(),
                linked_root_id: None,
                missing: false,
            });
        }
        own.push(worktree);
    }
    result
}

pub(crate) fn info(workspace: &RemoteWorkspace, host: &RemoteHost, is_main: bool) -> WorktreeInfo {
    let path_name = workspace
        .checkout
        .path
        .rsplit('/')
        .next()
        .unwrap_or(&workspace.checkout.path);
    WorktreeInfo {
        path: format!("{WORKTREE_PREFIX}{}", workspace.id),
        name: workspace
            .display_name
            .clone()
            .unwrap_or_else(|| path_name.to_owned()),
        branch: workspace.checkout.branch.clone(),
        head: Some(workspace.checkout.head.clone()),
        base_ref: None,
        is_main,
        locked: false,
        prunable: false,
        destination: Some(WorktreeDestination {
            host_id: host.id.clone(),
            label: host.label.clone(),
            path: workspace.checkout.path.clone(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_server::rpc::RemoteCheckout;

    fn test_state(profile: &std::path::Path) -> RemoteState {
        let database = crate::persistence::AppDatabase::open(&profile.join("app.db")).unwrap();
        RemoteState::new(
            profile.to_path_buf(),
            std::sync::Arc::new(database),
            profile.to_path_buf(),
        )
    }

    fn entry(host: &RemoteHost, anchor: Option<&str>) -> RemoteWorkspace {
        RemoteWorkspace {
            id: Uuid::new_v4().to_string(),
            host_id: host.id.clone(),
            checkout: RemoteCheckout {
                path: "/home/dev/same".to_owned(),
                git_common_dir: "/home/dev/repo.git".to_owned(),
                git_identity: "1:11".to_owned(),
                branch: Some("feature/same".to_owned()),
                head: "a".repeat(40),
            },
            linked_repo_id: anchor.map(str::to_owned),
            scope_id: None,
            display_name: None,
        }
    }

    fn host(alias: &str) -> RemoteHost {
        RemoteHost {
            id: Uuid::new_v4().to_string(),
            label: alias.to_owned(),
            alias: alias.to_owned(),
            server_directory: None,
            status: Default::default(),
            connection_detail: None,
        }
    }

    #[test]
    fn regular_project_owns_its_ssh_worktrees_without_a_separate_project() {
        let a = host("alpha");
        let b = host("beta");
        let hosts = BTreeMap::from([(a.id.clone(), a.clone()), (b.id.clone(), b.clone())]);
        let catalog = project_catalog(
            vec![entry(&a, Some("local")), entry(&b, Some("local"))],
            &hosts,
            &BTreeSet::from(["local"]),
        );
        assert!(catalog.repos.is_empty());
        let own = &catalog.worktrees["local"];
        assert_eq!(own.len(), 2);
        assert!(own.iter().all(|tree| !tree.is_main));
        assert_eq!(own[0].branch, own[1].branch);
        assert_ne!(own[0].path, own[1].path);
        assert_eq!(
            own[0].destination.as_ref().unwrap().path,
            own[1].destination.as_ref().unwrap().path
        );
    }

    #[test]
    fn imported_checkouts_of_one_repository_group_under_one_standard_repo() {
        let a = host("alpha");
        let b = host("beta");
        let hosts = BTreeMap::from([(a.id.clone(), a.clone()), (b.id.clone(), b.clone())]);
        let catalog = project_catalog(
            vec![entry(&a, None), entry(&a, None), entry(&b, None)],
            &hosts,
            &BTreeSet::new(),
        );
        assert_eq!(catalog.repos.len(), 2);
        assert_eq!(catalog.worktrees[&catalog.repos[0].id].len(), 2);
        assert_eq!(catalog.worktrees[&catalog.repos[1].id].len(), 1);
        assert!(catalog.worktrees[&catalog.repos[0].id][0].is_main);
        assert!(!catalog.worktrees[&catalog.repos[0].id][1].is_main);
    }

    #[test]
    fn remote_namespace_cannot_fall_back_to_local_or_use_an_unregistered_key() {
        let temp = tempfile::tempdir().unwrap();
        let state = test_state(temp.path());
        assert!(state.workspace_for_key("/home/dev/same").unwrap().is_none());
        assert!(
            state
                .workspace_for_key("lynx-ssh:///home/dev/same")
                .is_err()
        );
        assert!(
            state
                .workspace_for_key(&format!("{WORKTREE_PREFIX}{}", Uuid::new_v4()))
                .is_err()
        );
    }

    #[test]
    fn terminal_start_reservations_record_counts_only_for_registered_ssh_keys() {
        let temp = tempfile::tempdir().unwrap();
        let state = test_state(temp.path());
        let registered = state.hosts.save(None, "Build", "builder", None).unwrap();
        let saved = state
            .remember(&registered, entry(&registered, None).checkout, None)
            .unwrap();
        let key = format!("{WORKTREE_PREFIX}{}", saved.id);
        assert!(state.reserve_ssh_terminal("/tmp/local").is_err());
        assert!(
            state
                .reserve_ssh_terminal(&format!("{WORKTREE_PREFIX}{}", Uuid::new_v4()))
                .is_err()
        );
        let first = state.reserve_ssh_terminal(&key).unwrap();
        let second = state.reserve_ssh_terminal(&key).unwrap();
        assert_eq!(
            state.terminal_starts.lock().unwrap().get(&saved.id),
            Some(&2)
        );
        drop(first);
        assert_eq!(
            state.terminal_starts.lock().unwrap().get(&saved.id),
            Some(&1)
        );
        drop(second);
        assert!(state.terminal_starts.lock().unwrap().is_empty());
    }
}
