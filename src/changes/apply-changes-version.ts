import type { WorktreeChangesChanged } from "@/bindings";
import { useChangesStore } from "@/changes/changes-store";
import { refreshWorktreeBranch } from "@/changes/refresh-worktree-git";

/** A version of the changed files from the backend. When HEAD moved, the branch and the commits are read again too. */
export function applyChangesVersion(change: WorktreeChangesChanged): void {
  useChangesStore.getState().receive(change);
  if (change.git) void refreshWorktreeBranch(change.worktreePath);
}
