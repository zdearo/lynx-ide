import { create } from "zustand";

type NoteCreation = {
  open: boolean;
  name: string;
  body: string;
  pinToMap: boolean;
};

export const emptyNoteCreation: NoteCreation = {
  open: false,
  name: "",
  body: "",
  pinToMap: false,
};

// The panel can unmount during expand, close, or worktree switches without losing the draft.
export const useTeamNoteCreations = create<{
  drafts: Record<string, NoteCreation>;
  update: (worktree: string, patch: Partial<NoteCreation>) => void;
  clear: (worktree: string) => void;
}>((set) => ({
  drafts: {},
  update: (worktree, patch) =>
    set(({ drafts }) => ({
      drafts: {
        ...drafts,
        [worktree]: { ...emptyNoteCreation, ...drafts[worktree], ...patch },
      },
    })),
  clear: (worktree) =>
    set(({ drafts }) => {
      const next = { ...drafts };
      delete next[worktree];
      return { drafts: next };
    }),
}));
