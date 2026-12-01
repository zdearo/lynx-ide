import { create } from "zustand";

import {
  commands,
  type ChangedFile,
  type WorktreeChangesChanged,
} from "@/bindings";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";

export interface WorktreeChanges {
  files: ChangedFile[];
  status: "loading" | "ready" | "error";
  error: string | null;
  /** The backend's version of the list. It grows with each change, so a diff on screen knows to look again. */
  version: number;
}

const NONE: WorktreeChanges = {
  files: [],
  status: "loading",
  error: null,
  version: 0,
};

interface ChangesStoreState {
  byWorktree: Record<string, WorktreeChanges>;
  /** Takes a version the backend sent. A version that is not newer than the one held is ignored. */
  receive: (change: WorktreeChangesChanged) => void;
  /** Asks the backend to read the changes again now, after this screen changed something on disk. */
  refresh: (worktreePath: string) => Promise<void>;
  /** The backend could not read the worktree. The last list stays on screen when there is one. */
  fail: (worktreePath: string, error: string) => void;
}

function sameFiles(a: ChangedFile[], b: ChangedFile[]): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

export const useChangesStore = create<ChangesStoreState>((set, get) => ({
  byWorktree: {},

  receive(change) {
    set((state) => {
      const current = state.byWorktree[change.worktreePath] ?? NONE;
      if (change.version <= current.version) return state;
      return {
        byWorktree: {
          ...state.byWorktree,
          [change.worktreePath]: {
            // Same list, same array: rows do not redraw for nothing.
            files: sameFiles(current.files, change.files)
              ? current.files
              : change.files,
            status: "ready",
            error: null,
            version: change.version,
          },
        },
      };
    });
  },

  async refresh(worktreePath) {
    try {
      await unwrap(commands.refreshChanges(worktreePath));
    } catch (error) {
      get().fail(worktreePath, errorMessage(error));
    }
  },

  fail(worktreePath, error) {
    set((state) => {
      const before = state.byWorktree[worktreePath] ?? NONE;
      return {
        byWorktree: {
          ...state.byWorktree,
          [worktreePath]: {
            ...before,
            status: before.files.length ? before.status : "error",
            error,
          },
        },
      };
    });
  },
}));

/** The change entry of one path, or undefined when the file is not modified. */
export function changeOf(
  changes: WorktreeChanges | undefined,
  path: string,
): ChangedFile | undefined {
  return changes?.files.find((file) => file.path === path);
}
