import { useMemo } from "react";

import { useTerminalStore } from "@/terminal/terminal-store";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import {
  claimsOfWindow,
  filterIsUnrestricted,
  ownerOfClaim,
  ownerOfClaimInContext,
  windowContentFilter,
  type WindowContentFilter,
} from "@/windows/window-ownership";
import { useWindowStore } from "@/windows/window-store";
import type { WindowClaim } from "@/windows/window-types";

/** The label that owns this exact claim, reactive to every window change. */
export function useWindowOwner(claim: WindowClaim): string {
  const windows = useWindowStore((state) => state.windows);
  return ownerOfClaim(windows, claim);
}

/**
 * The label that owns this claim through its whole hierarchy (workspace, project, worktree and
 * terminal), reactive to window and workspace changes.
 */
export function useWindowOwnerInContext(claim: WindowClaim): string {
  const windows = useWindowStore((state) => state.windows);
  const repos = useWorkspaceStore((state) => state.repos);
  const folders = useWorkspaceStore((state) => state.folders);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  const sessions = useTerminalStore((state) => state.sessions);
  return ownerOfClaimInContext(
    windows,
    { repos, folders, worktrees, sessions },
    claim,
  );
}

/** The claims of a window; this window by default. */
export function useWindowClaims(label?: string): WindowClaim[] {
  const windows = useWindowStore((state) => state.windows);
  const ownLabel = useWindowStore((state) => state.label);
  const target = label ?? ownLabel;
  return useMemo(() => claimsOfWindow(windows, target), [windows, target]);
}

export function useWindowFilter(): WindowContentFilter {
  const windows = useWindowStore((state) => state.windows);
  const label = useWindowStore((state) => state.label);
  return useMemo(() => windowContentFilter(windows, label), [windows, label]);
}

export function useIsMainWindow(): boolean {
  return useWindowStore((state) =>
    filterIsUnrestricted(windowContentFilter(state.windows, state.label)),
  );
}
