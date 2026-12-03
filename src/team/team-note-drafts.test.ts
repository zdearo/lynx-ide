import { afterEach, describe, expect, it } from "vitest";

import {
  clearTeamNoteDraft,
  startTeamNoteDraft,
  teamNoteKey,
  useTeamNoteDrafts,
} from "@/team/team-note-drafts";

const note = { worktree: "/project-a", name: "Plan", body: "Base" };

afterEach(() => useTeamNoteDrafts.setState({ drafts: {} }));

describe("unsaved team note drafts", () => {
  it("keeps the draft and its conflict base when reopening an edited note", () => {
    startTeamNoteDraft(note);
    const key = teamNoteKey(note);
    const store = useTeamNoteDrafts.getState();
    store.setDraft(key, {
      ...store.drafts[key],
      text: "Local changes",
      conflict: true,
    });
    startTeamNoteDraft({ ...note, body: "Changed by a teammate" });
    expect(useTeamNoteDrafts.getState().drafts[key]).toEqual({
      base: "Base",
      text: "Local changes",
      conflict: true,
      saving: false,
    });
  });

  it("separates equal note names by worktree and forgets a discarded draft", () => {
    const other = { ...note, worktree: "/project-b", body: "Different" };
    startTeamNoteDraft(note);
    startTeamNoteDraft(other);
    clearTeamNoteDraft(note);
    expect(
      useTeamNoteDrafts.getState().drafts[teamNoteKey(note)],
    ).toBeUndefined();
    expect(useTeamNoteDrafts.getState().drafts[teamNoteKey(other)]?.text).toBe(
      "Different",
    );
  });
});
