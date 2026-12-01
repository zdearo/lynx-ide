import { useEffect } from "react";

import { commands } from "@/bindings";
import { applyChangesVersion } from "@/changes/apply-changes-version";
import { useChangesStore } from "@/changes/changes-store";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";

/**
 * Asks the backend to watch the worktree on screen. It then sends the changed files as they change,
 * so the screen does not read them on a timer of its own.
 */
export function useWorktreeWatch(worktreePath: string | null) {
  useEffect(() => {
    unwrap(commands.watchWorktree(worktreePath))
      // The first version comes back as the answer, so no event can be missed before the listener is set.
      .then((change) => {
        if (change) applyChangesVersion(change);
      })
      .catch((error: unknown) => {
        if (worktreePath)
          useChangesStore.getState().fail(worktreePath, errorMessage(error));
      });
  }, [worktreePath]);
}
