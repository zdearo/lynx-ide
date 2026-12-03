import type { Folder, Repo, WorktreeInfo } from "@/bindings";
import { buildProjectTree, type ProjectNode } from "./project-tree";

export type ScopeId = string | null;

export interface ProjectScope {
  workspace: Folder | null;
  nodes: ProjectNode[];
  repos: Repo[];
  linkedRoots: Folder[];
}

interface ProjectScopes {
  scopes: ProjectScope[];
  byId: Map<ScopeId, ProjectScope>;
  byRepo: Map<string, ScopeId>;
}

const cache = new WeakMap<
  readonly Folder[],
  WeakMap<readonly Repo[], ProjectScopes>
>();

/**
 * Existing top-level folders are workspaces, and their first children are groups.
 * Deeper ancestors are folded into the nearest visible group without writing to
 * disk or replacing database IDs. Linked scans can keep producing their original
 * hierarchy and honoring exclusions, including for a source below a legacy group.
 */
export function projectScopes(
  folders: readonly Folder[],
  repos: readonly Repo[],
): ProjectScopes {
  let byRepos = cache.get(folders);
  if (!byRepos) cache.set(folders, (byRepos = new WeakMap()));
  const cached = byRepos.get(repos);
  if (cached) return cached;

  const top = buildProjectTree(folders, repos);
  const byRepo = new Map<string, ScopeId>();
  const makeScope = (
    workspace: Folder | null,
    source: ProjectNode[],
  ): ProjectScope => {
    const id = workspace?.id ?? null;
    const all: Repo[] = [];
    const linkedRoots: Folder[] = [];
    const track = (folder: Folder) => {
      if (folder.sourcePath && folder.linkedRootId === folder.id)
        linkedRoots.push(folder);
    };
    if (workspace) track(workspace);
    const collect = (nodes: ProjectNode[]): ProjectNode[] =>
      nodes.flatMap((node) => {
        if (node.kind === "folder") {
          track(node.folder);
          return collect(node.children);
        }
        byRepo.set(node.repo.id, id);
        all.push(node.repo);
        return [node];
      });
    const nodes = source.flatMap((node): ProjectNode[] => {
      if (node.kind === "repo") return collect([node]);
      track(node.folder);
      return [{ ...node, children: collect(node.children) }];
    });
    return { workspace, nodes, repos: all, linkedRoots };
  };
  const unassigned = makeScope(
    null,
    top.filter((node) => node.kind === "repo"),
  );
  const scopes = top.flatMap((node) =>
    node.kind === "folder" ? [makeScope(node.folder, node.children)] : [],
  );
  const byId = new Map(
    scopes.map((scope) => [scope.workspace!.id as ScopeId, scope]),
  );
  byId.set(null, unassigned);
  if (unassigned.repos.length > 0 || scopes.length === 0)
    scopes.push(unassigned);
  const result = { scopes, byId, byRepo };
  byRepos.set(repos, result);
  return result;
}

export function scopeOwningPath(
  index: ProjectScopes,
  worktrees: Record<string, WorktreeInfo[]>,
  path: string,
): ScopeId | undefined {
  for (const [id, scope] of index.byRepo) {
    if (worktrees[id]?.some((worktree) => worktree.path === path)) return scope;
  }
}

export function worktreeInScope(
  scope: ProjectScope | undefined,
  worktrees: Record<string, WorktreeInfo[]>,
  preferred?: string,
): string | null {
  const available = scope?.repos.filter((repo) => !repo.missing) ?? [];
  if (
    preferred &&
    available.some((repo) =>
      worktrees[repo.id]?.some(
        (worktree) => worktree.path === preferred && !worktree.prunable,
      ),
    )
  )
    return preferred;
  for (const repo of available) {
    const primary = worktrees[repo.id]?.find((worktree) => !worktree.prunable);
    if (primary) return primary.path;
  }
  return null;
}
