import { commands } from "@/bindings";
import { refreshWorktreeGit } from "@/changes/refresh-worktree-git";
import { unwrap } from "@/lib/ipc-result";
import { useRefreshWhileVisible } from "@/lib/use-refresh-while-visible";

/** A fetch reaches the network, so once a minute is plenty for "behind" to stay honest. */
const FETCH_MS = 60_000;
const fetching = new Map<string, Promise<void>>();

/** Window focus and a visible panel can ask at the same time. Join an
 * outstanding fetch for that worktree rather than opening more SSH sessions. */
export function fetchWorktreeGit(worktreePath: string): Promise<void> {
  const current = fetching.get(worktreePath);
  if (current) return current;
  const next = (async () => {
    try {
      await unwrap(commands.fetchRemote(worktreePath));
    } catch {
      // Offline or no remote: the branch state is still worth reading.
    }
    await refreshWorktreeGit(worktreePath);
  })().finally(() => {
    fetching.delete(worktreePath);
  });
  fetching.set(worktreePath, next);
  return next;
}

/** Asks the remote for news while the Changes tab is on screen, then reads the branch state again. */
export function useRemoteFetch(worktreePath: string | null) {
  useRefreshWhileVisible(
    worktreePath,
    (path) => void fetchWorktreeGit(path),
    FETCH_MS,
  );
}
