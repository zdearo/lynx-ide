import { describe, expect, it, vi } from "vitest";

import { useEditorStore } from "@/editor/editor-store";
import { openTurnChange } from "@/team/team-report";
import type { TurnFile } from "@/team/turn-changes";
import { useWorkspaceStore } from "@/workspace/workspace-store";

const file = (path: string, kind: TurnFile["kind"]): TurnFile => ({
  path,
  originalPath: null,
  kind,
});

describe("openTurnChange", () => {
  it("opens a changed file in its own worktree, after selecting that worktree", () => {
    const select = vi
      .spyOn(useWorkspaceStore.getState(), "selectWorktree")
      .mockImplementation(() => undefined);
    const open = vi
      .spyOn(useEditorStore.getState(), "open")
      .mockResolvedValue(undefined);

    openTurnChange("/repo-worktrees/task", file("src/login.ts", "modified"));

    expect(select).toHaveBeenCalledWith("/repo-worktrees/task");
    expect(open).toHaveBeenCalledWith("/repo-worktrees/task", "src/login.ts", {
      preview: false,
      view: "diff",
      originalPath: null,
    });
    select.mockRestore();
    open.mockRestore();
  });

  it("does not open a deleted or committed file, nor a path that leaves its worktree", () => {
    const open = vi
      .spyOn(useEditorStore.getState(), "open")
      .mockResolvedValue(undefined);

    openTurnChange("/repo", file("docs/old.md", "deleted"));
    openTurnChange("/repo", file("src/done.ts", "committed"));
    openTurnChange("/repo", file("../outside.ts", "modified"));
    openTurnChange("/repo", file("/etc/passwd", "modified"));

    expect(open).not.toHaveBeenCalled();
    open.mockRestore();
  });
});
