import { describe, expect, it } from "vitest";

import type { Repo, TerminalInfo, WorktreeInfo } from "@/bindings";

import {
  inboxItems,
  waiting,
  botOfItem,
  waitingOnBots,
  type InboxItem,
  type InboxKind,
} from "./inbox-items";

const session = (id: string, patch: Partial<TerminalInfo>) =>
  ({
    id,
    worktreePath: "/code/app",
    running: true,
    startedAt: 1,
    harness: "claude",
    agentStatus: "idle",
    title: null,
    ...patch,
  }) as TerminalInfo;

describe("inboxItems", () => {
  const repos = [{ id: "r", name: "app" }] as Repo[];
  const worktrees = {
    r: [{ path: "/code/app", branch: "main", name: "app" }] as WorktreeInfo[],
  };

  it("lists what waits on the user first and leaves work in progress out of the count", () => {
    const items = inboxItems(
      [
        session("working", { agentStatus: "working" }),
        session("done", { agentStatus: "done" }),
        session("asks", { agentStatus: "needsYou" }),
        session("idle", {}),
        session("exited", { agentStatus: "needsYou", running: false }),
      ],
      [
        {
          id: "c1",
          worktree: "/code/other",
          agent: "claude",
          transcript: {
            busy: true,
            items: [
              {
                kind: "permission",
                id: 3,
                tool: {
                  id: "t",
                  title: "Run tests",
                  kind: null,
                  status: null,
                  diffs: [],
                },
                choices: [],
              },
            ],
          },
        },
      ],
      repos,
      worktrees,
    );

    expect(items.map((item) => item.kind)).toEqual([
      "permission",
      "needsYou",
      "done",
      "working",
    ]);
    expect(items[0].place).toBe("other");
    expect(items[1].place).toBe("app / main");
    expect(waiting(items)).toHaveLength(3);
  });

  it("opens a worker's permission on the conversation that asked for it", () => {
    const items = inboxItems(
      [],
      [
        {
          id: "worker-1",
          worktree: "/code/app",
          agent: "claude",
          place: "Ada / Tester",
          origin: "bot:ada:main",
          transcript: {
            busy: true,
            items: [
              {
                kind: "permission",
                id: 1,
                tool: { title: "Bash" },
                choices: [],
                answer: null,
              },
            ],
          } as never,
        },
      ],
      repos,
      worktrees,
    );
    expect(items[0]).toMatchObject({
      chatId: "worker-1",
      origin: "bot:ada:main",
      place: "Ada / Tester",
    });
  });
});

it("only what waits in a bot or a channel counts for the Bots button", () => {
  const item = (kind: InboxKind, more: Partial<InboxItem>): InboxItem => ({
    key: kind,
    kind,
    worktree: "",
    place: "",
    harness: null,
    title: null,
    ...more,
  });
  const found = waitingOnBots([
    item("permission", { chatId: "bot:lead:main" }),
    item("needsYou", { chatId: "worker-1", origin: "channel:eng" }),
    item("needsYou", { held: { bot: "ops" } as InboxItem["held"] }),
    item("working", { chatId: "bot:lead:main" }),
    item("done", { chatId: "chat-1" }),
  ]);
  expect(found.map(botOfItem)).toEqual(["bot:lead", "channel:eng", "bot:ops"]);
});
