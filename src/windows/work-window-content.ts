import type { Folder, Repo, WorktreeInfo } from "@/bindings";
import { ownerOfWorktree } from "@/windows/window-ownership";
import type {
  WindowClaim,
  WindowClaimKind,
  WindowInfo,
} from "@/windows/window-types";
import { projectScopes } from "@/workspace/projects/project-scopes";

export interface WorkWindowPane extends WindowClaim {
  key: `${WindowClaimKind}:${string}`;
}

const ORDER: WindowClaimKind[] = [
  "workspace",
  "project",
  "worktree",
  "terminal",
  "bot",
];

/** One pane per thing this window owns, each with its own layout. */
export function workWindowContent(
  claims: readonly WindowClaim[],
): WorkWindowPane[] {
  const panes = new Map<string, WorkWindowPane>();
  for (const { kind, id } of claims) {
    const key = `${kind}:${id}` as const;
    panes.set(key, { key, kind, id });
  }
  return [...panes.values()].sort(
    (a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind),
  );
}

export interface PaneProject {
  repo: Repo;
  worktrees: WorktreeInfo[];
}

export interface PaneContext {
  windows: readonly WindowInfo[];
  label: string;
  repos: readonly Repo[];
  folders: readonly Folder[];
  worktrees: Record<string, WorktreeInfo[]>;
}

/** The workspace id of a workspace claim; null is "No workspace". */
export const claimedScope = (id: string) =>
  id === "" || id === "unassigned" ? null : id;

/** The projects and worktrees a workspace, project or worktree pane shows. */
export function paneProjects(
  pane: WorkWindowPane,
  context: PaneContext,
): PaneProject[] {
  const scopes = projectScopes([...context.folders], [...context.repos]);
  return context.repos.flatMap((repo) => {
    if (
      pane.kind === "workspace" &&
      scopes.byRepo.get(repo.id) !== claimedScope(pane.id)
    )
      return [];
    if (pane.kind === "project" && repo.id !== pane.id) return [];
    const worktrees = (context.worktrees[repo.id] ?? []).filter(
      (worktree) =>
        !worktree.prunable &&
        (pane.kind !== "worktree" || worktree.path === pane.id) &&
        // What moved to yet another window is not shown here.
        ownerOfWorktree(context.windows, context, worktree.path) ===
          context.label,
    );
    if (pane.kind === "worktree" && worktrees.length === 0) return [];
    return [{ repo, worktrees }];
  });
}
