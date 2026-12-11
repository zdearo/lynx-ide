//! The projects a bot may access. Approval includes project context and coordinator membership in its main team.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use specta::Type;

use super::bot_catalog::PreparedGitHubReview;
use super::bot_configuration::ConfigurationChange;
use crate::workspace::workspace_models::WorktreeInfo;

/// A repository registered in Lynx, as a bot may name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoRef {
    pub id: String,
    pub name: String,
}

/// What Lynx knows about the registered repositories. The app implements it; tests use a fake.
pub trait RegisteredRepos: Send + Sync {
    fn repos(&self) -> Vec<RepoRef>;
    /// The main folder of a repository and the folder of each worktree. Empty for an unknown id.
    fn folders_of(&self, repo_id: &str) -> Vec<PathBuf>;
    /// The live registered destinations of a project, not guesses from names or paths.
    fn project_worktrees(&self, _repo_id: &str) -> Result<Vec<WorktreeInfo>, String> {
        Ok(vec![])
    }
    /// Worktree identities used only by Team, never for a local subprocess.
    fn team_worktrees(&self, _repo_id: &str) -> Result<Vec<(String, bool)>, String> {
        Ok(vec![])
    }
}

/// Placement requested for one delegation. A host and checkout are never matched by display name.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectTarget {
    pub project_id: String,
    pub worktree: Option<String>,
    pub host_id: Option<String>,
}

pub fn target_worktree<'a>(
    trees: &'a [WorktreeInfo],
    worktree: Option<&str>,
    host_id: Option<&str>,
) -> Result<&'a WorktreeInfo, String> {
    let candidates = trees.iter().filter(|tree| {
        !tree.prunable
            && worktree.map_or(tree.is_main, |key| tree.path == key)
            && host_id.is_none_or(|host| {
                tree.destination
                    .as_ref()
                    .map_or("local", |dest| dest.host_id.as_str())
                    == host
            })
    });
    let mut candidates = candidates;
    match (candidates.next(), candidates.next()) {
        (Some(tree), None) => Ok(tree),
        _ => Err("This project/host/worktree does not resolve to exactly one registered checkout. Use bot_list_workspaces and select an exact worktree key; no fallback was used.".into()),
    }
}

/// A project the person let a bot read and coordinate workers in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    pub id: String,
    pub name: String,
}

/// Where an access request stands. A request is answered once: pending becomes approved or denied.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum AccessState {
    #[default]
    Pending,
    Approved,
    Denied,
}

/// What a bot asks the person for. The card in the chat is the same for every kind: it lists the
/// items, and the person approves or refuses. Only what approving does depends on the kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum RequestKind {
    /// Read a registered project and coordinate workers in its team.
    #[default]
    Project,
    /// Run commands that match patterns like `minha-cli *`.
    Commands,
    /// Legacy card: acknowledge existing project access, but never restore a revoked grant.
    Workers,
    Configuration,
    #[serde(rename = "githubReview")]
    GithubReview,
}

/// A bot's request, as the chat shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct AccessRequest {
    pub kind: RequestKind,
    /// What is asked: the project's name, or the command patterns.
    pub items: Vec<String>,
    /// The project asked for, when the kind is `project`.
    pub repo_id: Option<String>,
    pub state: AccessState,
    /// The change a configuration request proposes; applied only when the person approves it.
    pub configuration: Option<ConfigurationChange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub github_review: Option<Box<PreparedGitHubReview>>,
    /// ID of the reply this nonblocking request belongs below, if it was made during a direct turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after_reply: Option<String>,
}

impl AccessRequest {
    /// Whether `other` asks for the same thing, so a second one is not needed while this one waits.
    pub fn same_ask(&self, other: &Self) -> bool {
        let sorted = |request: &Self| {
            let mut items = request.items.clone();
            items.sort();
            items
        };
        self.kind == other.kind
            && self.repo_id == other.repo_id
            && self.configuration == other.configuration
            && self.github_review == other.github_review
            && sorted(self) == sorted(other)
    }
}

impl Default for AccessRequest {
    fn default() -> Self {
        Self {
            kind: RequestKind::Project,
            items: Vec::new(),
            repo_id: None,
            state: AccessState::Pending,
            configuration: None,
            github_review: None,
            after_reply: None,
        }
    }
}

/// The repository a bot named: by its id, or by its name when no id matches.
pub fn find_repo(repos: &[RepoRef], query: &str) -> Option<RepoRef> {
    let query = query.trim();
    if let Some(repo) = repos.iter().find(|repo| repo.id == query) {
        return Some(repo.clone());
    }
    let mut named = repos.iter().filter(|repo| repo.name == query);
    match (named.next(), named.next()) {
        (Some(only), None) => Some(only.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repos() -> Vec<RepoRef> {
        vec![
            RepoRef {
                id: "r1".to_owned(),
                name: "lynx".to_owned(),
            },
            RepoRef {
                id: "r2".to_owned(),
                name: "site".to_owned(),
            },
        ]
    }

    fn tree(path: &str, host: Option<&str>, is_main: bool) -> WorktreeInfo {
        WorktreeInfo {
            path: path.into(),
            name: "same friendly name".into(),
            branch: Some("main".into()),
            head: None,
            base_ref: None,
            is_main,
            locked: false,
            prunable: false,
            destination: host.map(|host_id| {
                crate::workspace::workspace_models::WorktreeDestination {
                    host_id: host_id.into(),
                    label: "same host label".into(),
                    path: "/remote/repo".into(),
                }
            }),
        }
    }

    #[test]
    fn project_targets_match_exact_checkout_and_host_without_fallback() {
        let mut choices = vec![
            tree("/local/repo", None, true),
            tree("ssh-key", Some("host-a"), false),
        ];
        assert_eq!(
            target_worktree(&choices, None, None).unwrap().path,
            "/local/repo"
        );
        assert_eq!(
            target_worktree(&choices, Some("ssh-key"), Some("host-a"))
                .unwrap()
                .path,
            "ssh-key"
        );
        for (path, host) in [
            (Some("same friendly name"), Some("host-a")),
            (Some("ssh-key"), Some("wrong-host")),
            (Some("ssh-key"), Some("local")),
            (None, Some("host-a")),
        ] {
            assert!(target_worktree(&choices, path, host).is_err());
        }
        choices[1].prunable = true;
        assert!(target_worktree(&choices, Some("ssh-key"), Some("host-a")).is_err());
        choices.push(tree("/other/main", None, true));
        assert!(target_worktree(&choices, None, None).is_err());
    }

    #[test]
    fn project_target_schema_non_authority_fields_are_closed() {
        let target: ProjectTarget =
            serde_json::from_str(r#"{"projectId":"p1","worktree":"w1","hostId":"h1"}"#).unwrap();
        assert_eq!(target.project_id, "p1");
        assert_eq!(target.worktree.as_deref(), Some("w1"));
        assert_eq!(target.host_id.as_deref(), Some("h1"));
        assert!(
            serde_json::from_str::<ProjectTarget>(r#"{"projectId":"p1","granted":true}"#).is_err()
        );
    }

    #[test]
    fn a_repo_is_found_by_its_id_or_its_name_and_nothing_else_is() {
        assert_eq!(
            find_repo(&repos(), "r2").map(|r| r.name),
            Some("site".to_owned())
        );
        assert_eq!(
            find_repo(&repos(), " lynx ").map(|r| r.id),
            Some("r1".to_owned())
        );
        assert_eq!(find_repo(&repos(), "outro"), None);
        let mut ambiguous = repos();
        ambiguous.push(RepoRef {
            id: "r3".into(),
            name: "lynx".into(),
        });
        assert_eq!(find_repo(&ambiguous, "lynx"), None);
        assert!(find_repo(&ambiguous, "r3").is_some());
    }
}
