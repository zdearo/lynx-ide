import { useEffect } from "react";

import { commands } from "@/bindings";
import { applyChangesVersion } from "@/changes/apply-changes-version";
import { useChangesStore } from "@/changes/changes-store";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { createWorktreeWatchQueue } from "@/watching/worktree-watch-queue";

const requestWatch = createWorktreeWatchQueue(async (path, isLatest) => {
  try {
    const change = await unwrap(commands.watchWorktree(path));
    // Even if the selection moved and came back while this ran, a repeated watch may not send another baseline.
    if (change) applyChangesVersion(change);
  } catch (error) {
    if (path && isLatest())
      useChangesStore.getState().fail(path, errorMessage(error));
  }
});

/** The backend pushes changes for the latest worktree selected on screen, with no frontend polling. */
export function useWorktreeWatch(worktreePath: string | null) {
  useEffect(() => {
    void requestWatch(worktreePath);
  }, [worktreePath]);
}
