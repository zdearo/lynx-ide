import { describe, expect, it } from "vitest";

import type { TerminalInfo, WorktreeInfo } from "@/bindings";

import { projectSessions } from "./project-sessions";

describe("projectSessions", () => {
  it("lists a project's sessions by age, naming only the other worktrees", () => {
    const rows = projectSessions(
      [
        { path: "/app", name: "app", branch: "main", isMain: true },
        { path: "/app-x", name: "app-x", branch: "feat/x", isMain: false },
      ] as WorktreeInfo[],
      [
        { id: "new", worktree: "/app", title: "Later", startedAt: 30 },
        { id: "other", worktree: "/elsewhere", title: "No", startedAt: 1 },
      ],
      { new: { busy: true, items: [] } },
      {},
      [
        {
          id: "t",
          worktreePath: "/app-x",
          shell: "zsh",
          harness: null,
          title: null,
          agentStatus: null,
          startedAt: 10,
        } as unknown as TerminalInfo,
      ],
    );

    expect(rows.map((r) => [r.id, r.branch, r.status])).toEqual([
      ["t", "feat/x", null],
      ["new", null, "working"],
    ]);
  });
});
