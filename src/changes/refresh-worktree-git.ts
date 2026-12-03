import { useBranchSyncStore } from "@/changes/branch-sync-store";
import { useChangesStore } from "@/changes/changes-store";
import { useCommitsStore } from "@/changes/commits/commits-store";

type Read = "branch" | "all";

interface Reading {
  /** The most complete follow-up requested while the current one is running. */
  next: Read | null;
  done: Promise<void>;
}

const reading = new Map<string, Reading>();

function readOnce(worktreePath: string, scope: Read) {
  return Promise.all([
    ...(scope === "all"
      ? [useChangesStore.getState().refresh(worktreePath)]
      : []),
    useBranchSyncStore.getState().refresh(worktreePath),
    useCommitsStore.getState().refresh(worktreePath),
  ]);
}

/**
 * Everything the Changes tab shows about a worktree's Git state, read again together. Timers,
 * window focus, the file watcher and saves all ask for this, often at once; each worktree reads
 * once at a time, and any asks made meanwhile share one more read that starts afterwards.
 */
export function refreshWorktreeGit(worktreePath: string): Promise<void> {
  return queueRead(worktreePath, "all");
}

/** Branch metadata after the backend already delivered a new version of the files. */
export function refreshWorktreeBranch(worktreePath: string): Promise<void> {
  return queueRead(worktreePath, "branch");
}

function queueRead(worktreePath: string, scope: Read): Promise<void> {
  const current = reading.get(worktreePath);
  if (current) {
    if (current.next !== "all") current.next = scope;
    return current.done;
  }
  const job: Reading = { next: scope, done: Promise.resolve() };
  reading.set(worktreePath, job);
  job.done = (async () => {
    try {
      while (job.next) {
        const next = job.next;
        job.next = null;
        await readOnce(worktreePath, next);
      }
    } finally {
      reading.delete(worktreePath);
    }
  })();
  return job.done;
}
