import { useMemo } from "react";

import { useTerminalStore } from "@/terminal/terminal-store";
import { agentsByWorktree } from "@/workspace/projects/collapsed-summary";
import {
  projectScopes,
  type ScopeId,
} from "@/workspace/projects/project-scopes";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import {
  filterScopeForWindow,
  filterWorktreesForWindow,
  windowContentFilter,
} from "@/windows/window-ownership";
import { useWindowStore } from "@/windows/window-store";

/** The workspaces this window shows, the current one and which of them hold an agent that needs the user. */
export function useWorkspaceScopes() {
  const repos = useWorkspaceStore((state) => state.repos);
  const folders = useWorkspaceStore((state) => state.folders);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  const activeId = useWorkspaceStore((state) => state.activeWorkspaceId);
  const sessions = useTerminalStore((state) => state.sessions);
  const agents = useMemo(() => agentsByWorktree(sessions), [sessions]);
  const windowLabel = useWindowStore((state) => state.label);
  const windows = useWindowStore((state) => state.windows);
  const index = useMemo(() => projectScopes(folders, repos), [folders, repos]);
  const windowFilter = useMemo(
    () => windowContentFilter(windows, windowLabel),
    [windows, windowLabel],
  );
  const visibleScopes = useMemo(() => {
    if (windowFilter.workspaces === null) return index.scopes;
    return index.scopes.flatMap((scope) => {
      const filtered = filterScopeForWindow(scope, worktrees, windowFilter);
      return filtered ? [filtered] : [];
    });
  }, [index, worktrees, windowFilter]);
  const active =
    visibleScopes.find((scope) => (scope.workspace?.id ?? null) === activeId) ??
    visibleScopes[0];
  const visibleWorktrees = useMemo(
    () =>
      active && windowFilter.worktrees !== null
        ? filterWorktreesForWindow(active, worktrees, windowFilter)
        : worktrees,
    [active, worktrees, windowFilter],
  );
  const attention = useMemo(() => {
    const result = new Set<ScopeId>();
    for (const [repoId, id] of index.byRepo) {
      if (
        visibleWorktrees[repoId]?.some(
          ({ path }) => agents.get(path)?.needingYou,
        )
      )
        result.add(id);
    }
    return result;
  }, [index, visibleWorktrees, agents]);
  const options =
    active && visibleScopes.includes(active)
      ? visibleScopes
      : active
        ? [...visibleScopes, active]
        : visibleScopes;
  return { options, active, attention, visibleWorktrees, windowFilter, agents };
}
