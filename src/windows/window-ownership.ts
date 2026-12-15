import type { Folder, Repo, TerminalInfo, WorktreeInfo } from "@/bindings";
import {
  projectScopes,
  type ProjectScope,
  type ScopeId,
} from "@/workspace/projects/project-scopes";
import type { ProjectNode } from "@/workspace/projects/project-tree";
import {
  isMainWindowLabel,
  MAIN_WINDOW_LABEL,
} from "@/windows/window-identity";
import {
  sameClaim,
  type WindowClaim,
  type WindowInfo,
} from "@/windows/window-types";

export interface OwnershipContext {
  repos: readonly Repo[];
  folders: readonly Folder[];
  worktrees: Readonly<Record<string, readonly WorktreeInfo[]>>;
  sessions?: readonly TerminalInfo[];
}

export interface WindowContentFilter {
  /** Null means no restriction (the main window). */
  workspaces: ReadonlySet<ScopeId> | null;
  projects: ReadonlySet<string> | null;
  worktrees: ReadonlySet<string> | null;
  terminals: ReadonlySet<string> | null;
  bots: ReadonlySet<string> | null;
}

const UNRESTRICTED: WindowContentFilter = {
  workspaces: null,
  projects: null,
  worktrees: null,
  terminals: null,
  bots: null,
};

export function claimsOfWindow(
  windows: readonly WindowInfo[],
  label: string,
): WindowClaim[] {
  return windows.find((window) => window.label === label)?.claims ?? [];
}

export function windowInfoOf(
  windows: readonly WindowInfo[],
  label: string,
): WindowInfo | undefined {
  return windows.find((window) => window.label === label);
}

function exactClaimWindow(
  windows: readonly WindowInfo[],
  claim: WindowClaim,
): WindowInfo | undefined {
  return windows.find((window) =>
    window.claims.some((candidate) => sameClaim(candidate, claim)),
  );
}

/** The label of the window that claims this exact item, or main when nobody does. */
export function ownerOfClaim(
  windows: readonly WindowInfo[],
  claim: WindowClaim,
): string {
  return exactClaimWindow(windows, claim)?.label ?? MAIN_WINDOW_LABEL;
}

function workspaceClaimId(id: ScopeId): string {
  return id ?? "";
}

function workspaceClaimMatches(claim: WindowClaim, scopeId: ScopeId): boolean {
  if (claim.kind !== "workspace") return false;
  if (claim.id === workspaceClaimId(scopeId)) return true;
  return scopeId === null && (claim.id === "" || claim.id === "unassigned");
}

export function ownerOfWorkspace(
  windows: readonly WindowInfo[],
  scopeId: ScopeId,
): string {
  for (const window of windows) {
    if (window.claims.some((claim) => workspaceClaimMatches(claim, scopeId)))
      return window.label;
  }
  return MAIN_WINDOW_LABEL;
}

export function ownerOfRepo(
  windows: readonly WindowInfo[],
  context: OwnershipContext,
  repoId: string,
): string {
  const exact = exactClaimWindow(windows, { kind: "project", id: repoId });
  if (exact) return exact.label;
  if (!context.repos.some((repo) => repo.id === repoId))
    return MAIN_WINDOW_LABEL;
  const scope = projectScopes(context.folders, context.repos).byRepo.get(
    repoId,
  );
  if (scope === undefined) return MAIN_WINDOW_LABEL;
  return ownerOfWorkspace(windows, scope);
}

export function ownerOfWorktree(
  windows: readonly WindowInfo[],
  context: OwnershipContext,
  path: string,
): string {
  const exact = exactClaimWindow(windows, { kind: "worktree", id: path });
  if (exact) return exact.label;
  for (const repo of context.repos) {
    if (repo.path === path) return ownerOfRepo(windows, context, repo.id);
    if (context.worktrees[repo.id]?.some((worktree) => worktree.path === path))
      return ownerOfRepo(windows, context, repo.id);
  }
  return MAIN_WINDOW_LABEL;
}

export function ownerOfTerminal(
  windows: readonly WindowInfo[],
  context: OwnershipContext,
  session: Pick<TerminalInfo, "id" | "worktreePath">,
): string {
  const exact = exactClaimWindow(windows, { kind: "terminal", id: session.id });
  if (exact) return exact.label;
  return ownerOfWorktree(windows, context, session.worktreePath);
}

export function ownerOfBot(
  windows: readonly WindowInfo[],
  botId: string,
): string {
  return ownerOfClaim(windows, { kind: "bot", id: botId });
}

export function ownerOfClaimInContext(
  windows: readonly WindowInfo[],
  context: OwnershipContext,
  claim: WindowClaim,
): string {
  switch (claim.kind) {
    case "workspace":
      return ownerOfWorkspace(
        windows,
        claim.id === "" || claim.id === "unassigned" ? null : claim.id,
      );
    case "project":
      return ownerOfRepo(windows, context, claim.id);
    case "worktree":
      return ownerOfWorktree(windows, context, claim.id);
    case "terminal": {
      const session = context.sessions?.find(
        (candidate) => candidate.id === claim.id,
      );
      if (session) return ownerOfTerminal(windows, context, session);
      return ownerOfClaim(windows, claim);
    }
    case "bot":
      return ownerOfBot(windows, claim.id);
  }
}

export function windowContentFilter(
  windows: readonly WindowInfo[],
  label: string,
): WindowContentFilter {
  if (isMainWindowLabel(label)) return UNRESTRICTED;
  const claims = claimsOfWindow(windows, label);
  const workspaces = new Set<ScopeId>();
  const projects = new Set<string>();
  const worktrees = new Set<string>();
  const terminals = new Set<string>();
  const bots = new Set<string>();
  for (const claim of claims) {
    if (claim.kind === "workspace")
      workspaces.add(
        claim.id === "" || claim.id === "unassigned" ? null : claim.id,
      );
    else if (claim.kind === "project") projects.add(claim.id);
    else if (claim.kind === "worktree") worktrees.add(claim.id);
    else if (claim.kind === "terminal") terminals.add(claim.id);
    else bots.add(claim.id);
  }
  return { workspaces, projects, worktrees, terminals, bots };
}

export function filterIsUnrestricted(filter: WindowContentFilter): boolean {
  return (
    filter.workspaces === null &&
    filter.projects === null &&
    filter.worktrees === null &&
    filter.terminals === null &&
    filter.bots === null
  );
}

function repoAllowedByWorktreeClaims(
  filter: WindowContentFilter,
  repoId: string,
  worktrees: Readonly<Record<string, readonly WorktreeInfo[]>>,
): boolean {
  return Boolean(
    worktrees[repoId]?.some((worktree) => filter.worktrees?.has(worktree.path)),
  );
}

function repoVisible(
  filter: WindowContentFilter,
  repoId: string,
  worktrees: Readonly<Record<string, readonly WorktreeInfo[]>>,
): boolean {
  if (filter.workspaces === null) return true;
  if (filter.projects?.has(repoId)) return true;
  return repoAllowedByWorktreeClaims(filter, repoId, worktrees);
}

/** The scope as this window sees it: only the claimed workspaces, projects and worktrees. */
export function filterScopeForWindow(
  scope: ProjectScope,
  worktrees: Readonly<Record<string, readonly WorktreeInfo[]>>,
  filter: WindowContentFilter,
): ProjectScope | null {
  if (filter.workspaces === null) return scope;
  const scopeId = scope.workspace?.id ?? null;
  if (filter.workspaces.has(scopeId)) return scope;

  const filterNodes = (nodes: ProjectNode[]): ProjectNode[] =>
    nodes.flatMap((node): ProjectNode[] => {
      if (node.kind === "folder") {
        const children = filterNodes(node.children);
        return children.length ? [{ ...node, children }] : [];
      }
      return repoVisible(filter, node.repo.id, worktrees) ? [node] : [];
    });

  const nodes = filterNodes(scope.nodes);
  if (nodes.length === 0) return null;
  return {
    ...scope,
    nodes,
    repos: scope.repos.filter((repo) =>
      repoVisible(filter, repo.id, worktrees),
    ),
  };
}

/** The worktrees this window may render, keeping the tree shape for the visible repos. */
export function filterWorktreesForWindow(
  scope: ProjectScope,
  worktrees: Readonly<Record<string, readonly WorktreeInfo[]>>,
  filter: WindowContentFilter,
): Record<string, WorktreeInfo[]> {
  if (filter.worktrees === null)
    return worktrees as Record<string, WorktreeInfo[]>;
  const scopeId = scope.workspace?.id ?? null;
  const workspaceClaimed = filter.workspaces?.has(scopeId) ?? false;
  const result: Record<string, WorktreeInfo[]> = {};
  for (const repo of scope.repos) {
    const list = worktrees[repo.id] ?? [];
    if (workspaceClaimed || filter.projects?.has(repo.id))
      result[repo.id] = [...list];
    else
      result[repo.id] = list.filter((worktree) =>
        filter.worktrees?.has(worktree.path),
      );
  }
  return result;
}

export function windowAllowsWorktree(
  windows: readonly WindowInfo[],
  label: string,
  context: OwnershipContext,
  path: string,
): boolean {
  return ownerOfWorktree(windows, context, path) === label;
}

export function windowAllowsTerminal(
  windows: readonly WindowInfo[],
  label: string,
  context: OwnershipContext,
  session: Pick<TerminalInfo, "id" | "worktreePath">,
): boolean {
  return ownerOfTerminal(windows, context, session) === label;
}
