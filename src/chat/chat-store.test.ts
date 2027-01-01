import { beforeEach, describe, expect, it, vi } from "vitest";

import type { ChatQueueEvent } from "@/bindings";
import { channelOfChat, shownIn, useChatStore } from "@/chat/chat-store";

const mocks = vi.hoisted(() => ({
  send: vi.fn(),
  history: vi.fn(),
  openBot: vi.fn(),
  queued: undefined as ((payload: unknown) => void) | undefined,
}));

vi.mock("sonner", () => ({ toast: { error: vi.fn() } }));
vi.mock("@/bindings", () => ({
  commands: {
    chatSend: mocks.send,
    chatHistory: mocks.history,
    botsOpenChat: mocks.openBot,
    chatModels: () => Promise.resolve({ status: "ok", data: [] }),
  },
  events: {
    chatStarted: { listen: vi.fn() },
    chatWorkerStarted: { listen: () => Promise.resolve(() => {}) },
    chatSessionEvent: { listen: () => Promise.resolve(() => {}) },
    remoteChatReset: { listen: () => Promise.resolve(() => {}) },
    remoteChatWorkers: { listen: () => Promise.resolve(() => {}) },
    chatQueueEvent: {
      listen: (handler: (event: { payload: unknown }) => void) => {
        mocks.queued = (payload) => handler({ payload });
        return Promise.resolve(() => {});
      },
    },
  },
}));

const queued = (payload: ChatQueueEvent) => mocks.queued?.(payload);

describe("the chat queue", () => {
  beforeEach(() => {
    mocks.send.mockReset().mockResolvedValue({ status: "ok", data: null });
    useChatStore.setState({
      chats: [],
      current: {},
      transcripts: {},
      queue: {},
    });
  });

  it("shows what the backend sent and what still waits", async () => {
    await useChatStore.getState().send("/w", "first");
    const id = useChatStore.getState().current["/w"]!;
    expect(useChatStore.getState().transcripts[id]).toBeUndefined();

    queued({
      session: id,
      queue: [{ id: 2, text: "second", images: [] }],
      sent: { text: "first", images: [] },
    });
    const { transcripts, queue } = useChatStore.getState();
    expect(transcripts[id]?.busy).toBe(true);
    expect(transcripts[id]?.items[0]).toEqual({ kind: "user", text: "first" });
    expect(queue[id]?.map((message) => message.text)).toEqual(["second"]);
  });

  it("says in the conversation when the message could not be handed over", async () => {
    mocks.send.mockRejectedValueOnce(new Error("no backend"));
    await useChatStore.getState().send("/w", "first");
    const id = useChatStore.getState().current["/w"]!;
    expect(useChatStore.getState().transcripts[id]?.items.at(-1)).toMatchObject(
      {
        kind: "error",
      },
    );
  });
});

describe("a saved conversation", () => {
  const page = (text: string, before: number | null) => ({
    status: "ok",
    data: {
      items: JSON.stringify([
        { kind: "user", text },
        { kind: "turn", startedAt: 1, endedAt: 2 },
      ]),
      before,
    },
  });

  beforeEach(() => {
    useChatStore.setState({
      chats: [{ id: "c", worktree: "/w", title: "t", startedAt: 1 }],
      current: {},
      transcripts: {},
      history: {},
    });
    mocks.history
      .mockReset()
      .mockResolvedValueOnce(page("newest", 7))
      .mockResolvedValueOnce(page("oldest", null));
  });

  it("is read when opened, once, and backwards on demand", async () => {
    const { open, read, readEarlier } = useChatStore.getState();
    open({ id: "c", worktree: "/w" });
    await read("c");
    await vi.waitFor(() =>
      expect(useChatStore.getState().history.c?.before).toBe(7),
    );
    await readEarlier("c");
    await readEarlier("c");

    expect(mocks.history.mock.calls).toEqual([
      ["c", null],
      ["c", 7],
    ]);
    const { transcripts, history } = useChatStore.getState();
    expect(
      transcripts.c?.items.flatMap((item) =>
        item.kind === "user" ? [item.text] : [],
      ),
    ).toEqual(["oldest", "newest"]);
    expect(history.c).toMatchObject({ before: null, turnsAbove: 1 });
  });
});

describe("a bot's conversation", () => {
  const id = "bot:ada:t1";

  beforeEach(() => {
    mocks.send.mockReset().mockResolvedValue({ status: "ok", data: null });
    mocks.history.mockReset().mockResolvedValue({
      status: "ok",
      data: { items: "[]", before: null },
    });
    mocks.openBot.mockReset().mockResolvedValue({
      status: "ok",
      data: [{ id: 4, text: "waiting", images: [] }],
    });
    useChatStore.setState({ chats: [], transcripts: {}, history: {} });
  });

  it("is read with its queue, though no session lists it", async () => {
    await useChatStore.getState().openBot("ada", "t1");

    expect(mocks.openBot).toHaveBeenCalledWith("ada", "t1");
    expect(mocks.history).toHaveBeenCalledWith(id, null);
    expect(useChatStore.getState().queue[id]).toHaveLength(1);
    expect(useChatStore.getState().chats).toEqual([]);
  });

  it("sends with the profile's model, asking for nothing unless it only plans", async () => {
    await useChatStore.getState().sendTo(id, "hi");
    await useChatStore.getState().sendTo(id, "/plan hi");

    const choice = (mode: string) => ({ model: null, effort: null, mode });
    expect(mocks.send.mock.calls).toEqual([
      [id, "", "claude", choice("all"), "hi", []],
      [id, "", "claude", choice("plan"), "/plan hi", []],
    ]);
  });

  it("is forgotten with its thread or its bot", async () => {
    await useChatStore.getState().openBot("ada", "t1");

    useChatStore.getState().forget("bot:ada:");

    expect(useChatStore.getState().history).toEqual({});
    expect(useChatStore.getState().queue[id]).toBeUndefined();
  });
});

it("shows a channel member's session in its channel", () => {
  expect(shownIn("bot:lead:ch-team")).toBe("channel:team");
  expect(shownIn("bot:lead:abc")).toBe("bot:lead:abc");
  expect(channelOfChat("channel:team")).toBe("team");
});
