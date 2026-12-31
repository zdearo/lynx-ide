import { describe, expect, it, vi } from "vitest";

vi.mock("@/inbox/reveal-worktree", () => ({ revealInProject: vi.fn() }));

import { hostChats } from "./host-chats";

const chat = (id: string, worktree: string) => ({
  id,
  worktree,
  title: id,
  startedAt: 0,
});

describe("hostChats", () => {
  it("lists only what works or waits on that host", () => {
    const listed = hostChats("h", {
      chats: [
        chat("busy", "lynx-ssh://a"),
        chat("idle", "lynx-ssh://a"),
        chat("other", "lynx-ssh://b"),
      ],
      workers: {
        w: {
          parent: "idle",
          member: "scout",
          role: "scout",
          task: "",
          agent: "claude",
          model: null,
          startedAt: 0,
        },
      },
      transcripts: {
        busy: { items: [], busy: true },
        other: { items: [], busy: true },
        w: {
          items: [{ kind: "question", id: 1, questions: [] }],
          busy: true,
        },
      },
      checkouts: [
        { id: "a", hostId: "h" },
        { id: "b", hostId: "x" },
      ],
    });
    expect(listed.map((entry) => [entry.id, entry.waiting])).toEqual([
      ["busy", false],
      ["w", true],
    ]);
  });
});
