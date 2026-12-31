import { beforeEach, describe, expect, it, vi } from "vitest";

const { reachable, chatSend } = vi.hoisted(() => ({
  reachable: vi.fn(async () => false),
  chatSend: vi.fn(async () => ({ status: "ok", data: null })),
}));

vi.mock("@/remote/machine-connection", () => ({
  isMachineConnected: reachable,
  hostOfWorktree: vi.fn(),
}));
vi.mock("@/bindings", () => ({
  commands: {
    chatSend,
    chatModels: vi.fn(async () => ({ status: "ok", data: [] })),
  },
  events: new Proxy(
    {},
    { get: () => ({ listen: vi.fn(async () => () => {}) }) },
  ),
}));

import { useChatStore } from "./chat-store";

const WORKTREE = "lynx-ssh://a";

describe("messages for a machine out of reach", () => {
  beforeEach(() => vi.useFakeTimers());

  it("waits as pending and is sent once when the machine answers", async () => {
    await useChatStore.getState().send(WORKTREE, "hello");
    const id = useChatStore.getState().current[WORKTREE]!;
    expect(useChatStore.getState().pending[id]).toHaveLength(1);
    expect(chatSend).not.toHaveBeenCalled();

    reachable.mockResolvedValue(true);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(chatSend).toHaveBeenCalledTimes(1);
    expect(useChatStore.getState().pending[id]).toHaveLength(0);
  });
});
