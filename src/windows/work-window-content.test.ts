import { describe, expect, it } from "vitest";

import {
  workWindowContent,
  workWindowContentKind,
} from "@/windows/work-window-content";

describe("workWindowContent", () => {
  it("keeps terminals and bots in a project window as extra panes", () => {
    const claims = [
      { kind: "project" as const, id: "p1" },
      { kind: "terminal" as const, id: "term" },
      { kind: "bot" as const, id: "bot-1" },
    ];
    const model = workWindowContent(claims);
    expect(model.hasWorkspace).toBe(true);
    expect(model.panes).toEqual([
      { key: "workspace", kind: "workspace" },
      { key: "terminal:term", kind: "terminal", id: "term" },
      { key: "bot:bot-1", kind: "bot", id: "bot-1" },
    ]);
    expect(workWindowContentKind(claims)).toEqual({
      kind: "mixed",
      panes: model.panes,
    });
  });

  it("keeps bots when a window owns terminals, and terminals when it owns bots", () => {
    expect(
      workWindowContentKind([
        { kind: "terminal", id: "term" },
        { kind: "bot", id: "bot-1" },
      ]),
    ).toEqual({
      kind: "mixed",
      panes: [
        { key: "terminal:term", kind: "terminal", id: "term" },
        { key: "bot:bot-1", kind: "bot", id: "bot-1" },
      ],
    });
  });

  it("keeps every workspace/project/worktree claim as one workspace pane", () => {
    const model = workWindowContent([
      { kind: "workspace", id: "ws" },
      { kind: "project", id: "p1" },
      { kind: "worktree", id: "/p1/feature" },
    ]);
    expect(model.hasWorkspace).toBe(true);
    expect(model.panes).toEqual([{ key: "workspace", kind: "workspace" }]);
    expect(workWindowContentKind([{ kind: "worktree", id: "/p1" }])).toEqual({
      kind: "workspace",
    });
  });

  it("deduplicates repeated terminal and bot claims without losing order", () => {
    const model = workWindowContent([
      { kind: "terminal", id: "b" },
      { kind: "terminal", id: "a" },
      { kind: "bot", id: "x" },
      { kind: "terminal", id: "b" },
      { kind: "bot", id: "x" },
    ]);
    expect(model.terminalIds).toEqual(["b", "a"]);
    expect(model.botIds).toEqual(["x"]);
    expect(model.panes.map((pane) => pane.key)).toEqual([
      "terminal:b",
      "terminal:a",
      "bot:x",
    ]);
  });

  it("is empty without claims", () => {
    expect(workWindowContentKind([])).toEqual({ kind: "empty" });
    expect(workWindowContent([]).panes).toEqual([]);
  });
});
