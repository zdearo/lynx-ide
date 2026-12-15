use std::collections::BTreeMap;

use super::window_labels::MAIN_WINDOW_LABEL;
use super::window_models::{WindowClaim, WindowClaimKind, WindowInfo};

/// The hierarchy the backend knows about when resolving a claim that has no exact owner.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowOwnershipContext {
    /// Repo id -> workspace (top-level folder) id; empty string is the unassigned scope.
    pub project_workspace: BTreeMap<String, String>,
    /// Worktree or repo root path -> repo id.
    pub worktree_project: BTreeMap<String, String>,
    /// Terminal session id -> worktree path.
    pub terminal_worktree: BTreeMap<String, String>,
}

pub type OwnershipContextSource = std::sync::Arc<dyn Fn() -> WindowOwnershipContext + Send + Sync>;

fn exact_owner(windows: &[WindowInfo], claim: &WindowClaim) -> Option<String> {
    windows
        .iter()
        .find(|window| window.claims.iter().any(|candidate| candidate == claim))
        .map(|window| window.label.clone())
}

fn workspace_claim_matches(claim: &WindowClaim, scope_id: &str) -> bool {
    if claim.kind != WindowClaimKind::Workspace {
        return false;
    }
    if claim.id == scope_id {
        return true;
    }
    scope_id.is_empty() && (claim.id.is_empty() || claim.id == "unassigned")
}

pub fn owner_of_workspace(windows: &[WindowInfo], scope_id: &str) -> String {
    for window in windows {
        if window
            .claims
            .iter()
            .any(|claim| workspace_claim_matches(claim, scope_id))
        {
            return window.label.clone();
        }
    }
    MAIN_WINDOW_LABEL.to_owned()
}

pub fn owner_of_project(
    windows: &[WindowInfo],
    context: &WindowOwnershipContext,
    repo_id: &str,
) -> String {
    if let Some(label) = exact_owner(
        windows,
        &WindowClaim {
            kind: WindowClaimKind::Project,
            id: repo_id.to_owned(),
        },
    ) {
        return label;
    }
    let Some(scope) = context.project_workspace.get(repo_id) else {
        return MAIN_WINDOW_LABEL.to_owned();
    };
    owner_of_workspace(windows, scope)
}

pub fn owner_of_worktree(
    windows: &[WindowInfo],
    context: &WindowOwnershipContext,
    path: &str,
) -> String {
    if let Some(label) = exact_owner(
        windows,
        &WindowClaim {
            kind: WindowClaimKind::Worktree,
            id: path.to_owned(),
        },
    ) {
        return label;
    }
    let Some(repo_id) = context.worktree_project.get(path) else {
        return MAIN_WINDOW_LABEL.to_owned();
    };
    owner_of_project(windows, context, repo_id)
}

pub fn resolve_terminal_owner(
    windows: &[WindowInfo],
    context: &WindowOwnershipContext,
    session_id: &str,
) -> String {
    if let Some(label) = exact_owner(
        windows,
        &WindowClaim {
            kind: WindowClaimKind::Terminal,
            id: session_id.to_owned(),
        },
    ) {
        return label;
    }
    let Some(path) = context.terminal_worktree.get(session_id) else {
        return MAIN_WINDOW_LABEL.to_owned();
    };
    owner_of_worktree(windows, context, path)
}

pub fn owner_of_bot(windows: &[WindowInfo], bot_id: &str) -> String {
    exact_owner(
        windows,
        &WindowClaim {
            kind: WindowClaimKind::Bot,
            id: bot_id.to_owned(),
        },
    )
    .unwrap_or_else(|| MAIN_WINDOW_LABEL.to_owned())
}

/// Resolves a claim through the exact owner first, then workspace > project > worktree > terminal.
pub fn resolve_claim_owner(
    windows: &[WindowInfo],
    context: &WindowOwnershipContext,
    claim: &WindowClaim,
) -> String {
    match claim.kind {
        WindowClaimKind::Workspace => {
            let scope = if claim.id.is_empty() || claim.id == "unassigned" {
                ""
            } else {
                claim.id.as_str()
            };
            owner_of_workspace(windows, scope)
        }
        WindowClaimKind::Project => owner_of_project(windows, context, &claim.id),
        WindowClaimKind::Worktree => owner_of_worktree(windows, context, &claim.id),
        WindowClaimKind::Terminal => resolve_terminal_owner(windows, context, &claim.id),
        WindowClaimKind::Bot => owner_of_bot(windows, &claim.id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(label: &str, claims: &[(WindowClaimKind, &str)]) -> WindowInfo {
        WindowInfo {
            label: label.to_owned(),
            number: if label == MAIN_WINDOW_LABEL { 1 } else { 2 },
            claims: claims
                .iter()
                .map(|(kind, id)| WindowClaim {
                    kind: *kind,
                    id: (*id).to_owned(),
                })
                .collect(),
        }
    }

    fn context() -> WindowOwnershipContext {
        let mut context = WindowOwnershipContext::default();
        context
            .project_workspace
            .insert("p1".to_owned(), "ws1".to_owned());
        context
            .project_workspace
            .insert("p2".to_owned(), "ws2".to_owned());
        context
            .project_workspace
            .insert("p3".to_owned(), String::new());
        context
            .worktree_project
            .insert("/p1".to_owned(), "p1".to_owned());
        context
            .worktree_project
            .insert("/p1/feature".to_owned(), "p1".to_owned());
        context
            .worktree_project
            .insert("/p2".to_owned(), "p2".to_owned());
        context
            .terminal_worktree
            .insert("term-a".to_owned(), "/p1/feature".to_owned());
        context
    }

    #[test]
    fn follows_workspace_project_worktree_terminal_hierarchy() {
        let windows = vec![
            window("work-1", &[(WindowClaimKind::Workspace, "ws1")]),
            window("work-2", &[(WindowClaimKind::Project, "p2")]),
            window("work-3", &[(WindowClaimKind::Worktree, "/p2/feature")]),
        ];
        let context = context();
        assert_eq!(owner_of_workspace(&windows, "ws1"), "work-1");
        assert_eq!(owner_of_project(&windows, &context, "p1"), "work-1");
        assert_eq!(owner_of_project(&windows, &context, "p2"), "work-2");
        assert_eq!(
            owner_of_project(&windows, &context, "p3"),
            MAIN_WINDOW_LABEL
        );
        assert_eq!(
            owner_of_worktree(&windows, &context, "/p1/feature"),
            "work-1"
        );
        assert_eq!(
            owner_of_worktree(&windows, &context, "/p2/feature"),
            "work-3"
        );
        assert_eq!(
            resolve_terminal_owner(&windows, &context, "term-a"),
            "work-1"
        );
    }

    #[test]
    fn exact_claim_wins_over_hierarchy() {
        let windows = vec![
            window("work-1", &[(WindowClaimKind::Project, "p1")]),
            window("work-2", &[(WindowClaimKind::Worktree, "/p1/feature")]),
        ];
        let context = context();
        assert_eq!(
            owner_of_worktree(&windows, &context, "/p1/feature"),
            "work-2"
        );
    }

    #[test]
    fn unassigned_workspace_matches_empty_and_unassigned_claims() {
        let windows = vec![window(
            "work-1",
            &[(WindowClaimKind::Workspace, "unassigned")],
        )];
        assert_eq!(owner_of_workspace(&windows, ""), "work-1");
        let windows = vec![window("work-2", &[(WindowClaimKind::Workspace, "")])];
        assert_eq!(owner_of_workspace(&windows, ""), "work-2");
    }

    #[test]
    fn unknown_claims_fall_back_to_main() {
        let windows = vec![window("work-1", &[(WindowClaimKind::Bot, "b1")])];
        let context = context();
        assert_eq!(owner_of_bot(&windows, "b1"), "work-1");
        assert_eq!(owner_of_bot(&windows, "gone"), MAIN_WINDOW_LABEL);
        assert_eq!(
            resolve_claim_owner(
                &windows,
                &context,
                &WindowClaim {
                    kind: WindowClaimKind::Terminal,
                    id: "gone".to_owned(),
                }
            ),
            MAIN_WINDOW_LABEL
        );
    }
}
