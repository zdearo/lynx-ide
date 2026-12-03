import { create } from "zustand";

import type { TeamNote } from "@/bindings";

type NoteIdentity = Pick<TeamNote, "worktree" | "name">;

export function teamNoteKey({ worktree, name }: NoteIdentity): string {
  return JSON.stringify([worktree, name]);
}

export type TeamNoteDraft = {
  base: string;
  text: string;
  conflict: boolean;
  saving: boolean;
};

export function newTeamNoteDraft(body: string): TeamNoteDraft {
  return { base: body, text: body, conflict: false, saving: false };
}

// In memory for this app session: layout changes and tab switches must not discard an unsaved edit.
export const useTeamNoteDrafts = create<{
  drafts: Record<string, TeamNoteDraft>;
  setDraft: (key: string, draft: TeamNoteDraft) => void;
  clear: (key: string) => void;
}>((set) => ({
  drafts: {},
  setDraft: (key, draft) =>
    set((state) => ({ drafts: { ...state.drafts, [key]: draft } })),
  clear: (key) =>
    set(({ drafts }) => {
      const next = { ...drafts };
      delete next[key];
      return { drafts: next };
    }),
}));

export function startTeamNoteDraft(note: TeamNote): void {
  const key = teamNoteKey(note);
  const store = useTeamNoteDrafts.getState();
  if (!store.drafts[key]) store.setDraft(key, newTeamNoteDraft(note.body));
}

export function clearTeamNoteDraft(note: NoteIdentity): void {
  useTeamNoteDrafts.getState().clear(teamNoteKey(note));
}
