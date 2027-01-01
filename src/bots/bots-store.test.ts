import { describe, expect, it, vi } from "vitest";

import type { BotSummary } from "@/bindings";
import { inChatCore, shownThreadOf, useBotsStore } from "@/bots/bots-store";

const mocks = vi.hoisted(() => ({ threads: vi.fn() }));

vi.mock("@/bindings", () => ({ commands: { botsThreads: mocks.threads } }));

const thread = (id: string) => ({
  id,
  title: id,
  createdAt: 1,
  updatedAt: 1,
  main: id === "b",
});

describe("with the chat core", () => {
  it("opens a bot on its main thread, not on the latest", async () => {
    mocks.threads
      .mockResolvedValueOnce({ status: "ok", data: [thread("a"), thread("b")] })
      .mockResolvedValue({ status: "ok", data: [thread("b"), thread("a")] });
    useBotsStore.setState({
      bots: [{ id: "ada", provider: "claude" } as BotSummary],
      selectedThreadByBot: {},
    });
    const shown = () => shownThreadOf(useBotsStore.getState(), "ada");

    useBotsStore.getState().select("ada");
    await useBotsStore.getState().loadThreads("ada");
    expect(shown()).toBe("b");

    // Another thread picked inside the bot lasts until the bot is opened again.
    useBotsStore.getState().selectThread("ada", "a");
    await useBotsStore.getState().loadThreads("ada");
    expect(shown()).toBe("a");
    useBotsStore.getState().select("ada");
    expect(shown()).toBe("b");
  });
});

it("keeps unreachable providers and automated threads on the older engine", () => {
  const state = {
    bots: [
      { id: "ada", provider: "claude" },
      { id: "gil", provider: "chatgpt" },
      { id: "gus", provider: "grok" },
    ] as BotSummary[],
  };
  expect(inChatCore(state, "ada", "a1")).toBe(true);
  expect(inChatCore(state, "ada", `auto-${"0".repeat(32)}`)).toBe(false);
  expect(inChatCore(state, "gil", "a1")).toBe(true);
  expect(inChatCore(state, "gus", "a1")).toBe(false);
});
