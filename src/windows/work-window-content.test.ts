import { describe, expect, it } from "vitest";

import type { Repo, WorktreeInfo } from "@/bindings";
import { paneProjects, workWindowContent } from "@/windows/work-window-content";

describe("workWindowContent", () => {
  it("makes one ordered pane per claim", () => {
    const panes = workWindowContent([
      { kind: "bot", id: "x" },
      { kind: "terminal", id: "b" },
      { kind: "project", id: "p1" },
      { kind: "terminal", id: "b" },
    ]);
    expect(panes.map((pane) => pane.key)).toEqual([
      "project:p1",
      "terminal:b",
      "bot:x",
    ]);
  });
});

describe("paneProjects", () => {
  const repo = { id: "p1", path: "/p1", folderId: null } as Repo;
  const main = { path: "/p1", prunable: false } as WorktreeInfo;
  const feature = { path: "/p1/feature", prunable: false } as WorktreeInfo;
  const context = {
    label: "work-a",
    windows: [
      {
        label: "work-a",
        number: 2,
        claims: [{ kind: "project" as const, id: "p1" }],
      },
      {
        label: "work-b",
        number: 3,
        claims: [{ kind: "worktree" as const, id: "/p1/feature" }],
      },
    ],
    repos: [repo],
    folders: [],
    worktrees: { p1: [main, feature] },
  };

  it("leaves out what moved to another window", () => {
    const [pane] = workWindowContent([{ kind: "project", id: "p1" }]);
    expect(paneProjects(pane, context)).toEqual([{ repo, worktrees: [main] }]);
  });

  it("shows a worktree pane only its worktree", () => {
    const [pane] = workWindowContent([{ kind: "worktree", id: feature.path }]);
    expect(paneProjects(pane, { ...context, label: "work-b" })).toEqual([
      { repo, worktrees: [feature] },
    ]);
  });
});
