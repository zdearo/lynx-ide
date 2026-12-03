import { afterEach, describe, expect, it } from "vitest";

import { useTeamNoteCreations } from "@/team/team-note-creations";

const state = () => useTeamNoteCreations.getState();
afterEach(() => useTeamNoteCreations.setState({ drafts: {} }));

describe("new note drafts", () => {
  it("keeps a dismissed draft in its own worktree and clears only the saved draft", () => {
    state().update("/worktrees/alpha", {
      open: true,
      name: "Acceptance",
      body: "- [x] Validate",
      pinToMap: true,
    });
    state().update("/worktrees/alpha", { open: false });
    state().update("/worktrees/beta", { open: true, body: "Unrelated" });
    expect(state().drafts["/worktrees/alpha"]).toMatchObject({
      open: false,
      name: "Acceptance",
      body: "- [x] Validate",
      pinToMap: true,
    });
    state().update("/worktrees/alpha", { open: true });
    expect(state().drafts["/worktrees/alpha"]?.body).toBe("- [x] Validate");
    state().clear("/worktrees/beta");
    expect(state().drafts["/worktrees/beta"]).toBeUndefined();
    expect(state().drafts["/worktrees/alpha"]?.open).toBe(true);
  });
});
