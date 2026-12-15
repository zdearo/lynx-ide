import type { Folder, Repo, TerminalInfo, WorktreeInfo } from "@/bindings";
import { useTerminalStore } from "@/terminal/terminal-store";
import { useWindowStore } from "@/windows/window-store";
import { ownerOfClaimInContext } from "@/windows/window-ownership";
import type { WindowInfo } from "@/windows/window-types";
import { useWorkspaceStore } from "@/workspace/workspace-store";

/** Everything needed to decide which window owns a terminal, read without side effects. */
export interface TerminalOwnershipSnapshot {
  label: string;
  windows: readonly WindowInfo[];
  bootstrapped: boolean;
  workspaceLoaded: boolean;
  repos: readonly Repo[];
  folders: readonly Folder[];
  worktrees: Readonly<Record<string, readonly WorktreeInfo[]>>;
  sessions: readonly TerminalInfo[];
}

export type TerminalOwnership =
  { status: "pending" } | { status: "owned" | "other"; owner: string };

/**
 * The window that owns a terminal: an exact terminal claim wins, then the worktree, project
 * and workspace hierarchy shared with the main tree. Returns null while the claims or the
 * workspace hierarchy are not loaded yet, so a hidden terminal never attaches in the wrong
 * window before ownership is known.
 */
export function resolveTerminalOwner(
  snapshot: TerminalOwnershipSnapshot,
  sessionId: string,
): string | null {
  if (!snapshot.bootstrapped) return null;
  const exact = snapshot.windows.find((window) =>
    window.claims.some(
      (claim) => claim.kind === "terminal" && claim.id === sessionId,
    ),
  );
  if (exact) return exact.label;
  const scopeClaimElsewhere = snapshot.windows.some(
    (window) =>
      window.label !== snapshot.label &&
      window.claims.some(
        (claim) =>
          claim.kind === "workspace" ||
          claim.kind === "project" ||
          claim.kind === "worktree",
      ),
  );
  if (scopeClaimElsewhere && !snapshot.workspaceLoaded) return null;
  return ownerOfClaimInContext(
    snapshot.windows,
    {
      repos: snapshot.repos,
      folders: snapshot.folders,
      worktrees: snapshot.worktrees,
      sessions: snapshot.sessions,
    },
    { kind: "terminal", id: sessionId },
  );
}

export function terminalOwnershipFor(
  snapshot: TerminalOwnershipSnapshot,
  sessionId: string,
): TerminalOwnership {
  const owner = resolveTerminalOwner(snapshot, sessionId);
  if (owner === null) return { status: "pending" };
  return owner === snapshot.label
    ? { status: "owned", owner }
    : { status: "other", owner };
}

/**
 * The sessions whose mounted xterm may stay in this window: the live ones this window owns.
 * A pending ownership keeps an existing terminal instead of dropping it while data loads;
 * another window's terminal is always released, even when its view is hidden or off-screen.
 */
export function keepHostedTerminals(
  snapshot: TerminalOwnershipSnapshot,
  liveIds: readonly string[],
): Set<string> {
  const keep = new Set<string>();
  for (const id of liveIds) {
    const owner = resolveTerminalOwner(snapshot, id);
    if (owner === null || owner === snapshot.label) keep.add(id);
  }
  return keep;
}

export function currentTerminalOwnershipSnapshot(): TerminalOwnershipSnapshot {
  const windows = useWindowStore.getState();
  const workspace = useWorkspaceStore.getState();
  const sessions = useTerminalStore.getState().sessions;
  return {
    label: windows.label,
    windows: windows.windows,
    bootstrapped: windows.bootstrapped,
    workspaceLoaded: workspace.loaded,
    repos: workspace.repos,
    folders: workspace.folders,
    worktrees: workspace.worktrees,
    sessions,
  };
}

export function useTerminalOwnership(sessionId: string): TerminalOwnership {
  const label = useWindowStore((state) => state.label);
  const windows = useWindowStore((state) => state.windows);
  const bootstrapped = useWindowStore((state) => state.bootstrapped);
  const workspaceLoaded = useWorkspaceStore((state) => state.loaded);
  const repos = useWorkspaceStore((state) => state.repos);
  const folders = useWorkspaceStore((state) => state.folders);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  const sessions = useTerminalStore((state) => state.sessions);
  return terminalOwnershipFor(
    {
      label,
      windows,
      bootstrapped,
      workspaceLoaded,
      repos,
      folders,
      worktrees,
      sessions,
    },
    sessionId,
  );
}
