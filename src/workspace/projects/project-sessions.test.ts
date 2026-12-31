import { describe, expect, it } from "vitest";

import type { TerminalInfo, WorktreeInfo } from "@/bindings";

import {
  dateGroup,
  listedSessions,
  projectSessions,
  type ProjectSession,
} from "./project-sessions";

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

  it("lists a bot's worker under its project, marked with the bot", () => {
    const rows = projectSessions(
      [{ path: "/app", name: "app", branch: "main", isMain: true }] as never,
      [],
      {},
      {},
      [],
      {},
      {
        "worker-1": {
          parent: "bot:ada:main",
          task: "Fix it",
          agent: "codex",
          worktree: "/app",
        },
        "worker-2": { parent: "chat-1", worktree: "/app" },
      },
      (parent) => (parent.startsWith("bot:") ? "Ada" : undefined),
    );
    expect(rows.map((r) => [r.id, r.kind, r.by])).toEqual([
      ["worker-1", "worker", "Ada"],
    ]);
  });

  it("leaves archived conversations to the search", () => {
    const list = (withArchived?: boolean) =>
      projectSessions(
        [{ path: "/app", name: "app", branch: "main", isMain: true }] as never,
        [
          {
            id: "old",
            worktree: "/app",
            title: "Old",
            startedAt: 1,
            archived: true,
          },
        ],
        {},
        {},
        [],
        {},
        {},
        undefined,
        withArchived,
      ).map((row) => row.id);
    expect(list()).toEqual([]);
    expect(list(true)).toEqual(["old"]);
  });
});

describe("listedSessions", () => {
  it("keeps what is active, opened or on screen, and every terminal", () => {
    const row = (id: string, more: Partial<ProjectSession> = {}) =>
      ({
        id,
        kind: "chat",
        status: null,
        active: false,
        ...more,
      }) as ProjectSession;
    const rows = [
      row("done", { status: "done" }),
      row("idle"),
      row("opened"),
      row("screen"),
      row("term", { kind: "terminal" }),
      row("worker", { kind: "worker" }),
      row("busy", { kind: "worker", active: true }),
    ];
    expect(
      listedSessions(rows, (r) => r.id === "screen", { opened: true }).map(
        (r) => r.id,
      ),
    ).toEqual(["done", "opened", "screen", "term", "busy"]);
  });
});

describe("dateGroup", () => {
  it("splits by calendar day", () => {
    const at = (day: number, hour: number) =>
      new Date(2026, 0, day, hour).getTime() / 1000;
    const now = at(10, 1);
    expect(
      [at(10, 0), at(9, 23), at(4, 0), at(3, 23)].map((t) => dateGroup(t, now)),
    ).toEqual(["today", "yesterday", "week", "older"]);
  });
});
