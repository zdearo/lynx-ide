import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { commands, events, type ConnectionView } from "@/bindings";
import {
  observeBotConnections,
  setBotConnections,
  useConnectionsStore,
} from "@/bots/connections/bot-connections-store";
import { ok } from "@/test-support";

vi.mock("@/bindings", () => ({
  commands: { botsConnections: vi.fn() },
  events: { botConnectionsChanged: { listen: vi.fn() } },
}));

const list = vi.mocked(commands.botsConnections);
const listen = vi.mocked(events.botConnectionsChanged.listen);
let callback: Parameters<typeof events.botConnectionsChanged.listen>[0];
const unlisten = vi.fn();
const disposers = new Set<() => void>();
let page: EventTarget & { hidden: boolean };

function result(id: string, direct = true) {
  const view: ConnectionView = {
    id,
    kind: "generic",
    relay: direct ? "" : "https://relay.example.test",
    url: "https://example.test/hooks/id",
    ...(direct ? { localUrl: "http://127.0.0.1:47180/hooks/id" } : {}),
    repo: "",
    enabled: true,
    tested: true,
    recent: [],
  };
  return ok({ connections: [view], signingSecret: null });
}

function observe(id: string) {
  const dispose = observeBotConnections(id);
  disposers.add(dispose);
  return () => {
    disposers.delete(dispose);
    dispose();
  };
}

function changed(bot: string) {
  callback({ id: 1, event: "bot-connections-changed", payload: { bot } });
}

const state = (bot: string) => useConnectionsStore.getState()[bot];
const advance = (ms = 0) => vi.advanceTimersByTimeAsync(ms);

beforeEach(() => {
  vi.resetAllMocks();
  vi.useFakeTimers();
  page = Object.assign(new EventTarget(), { hidden: false });
  vi.stubGlobal("document", page);
  listen.mockImplementation(async (notify) => {
    callback = notify;
    return unlisten;
  });
  list.mockResolvedValue(result("initial"));
});

afterEach(() => {
  for (const dispose of disposers) dispose();
  disposers.clear();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("connection refresh", () => {
  it("shares one listener and one read per bot, and coalesces relevant events", async () => {
    const closeFirst = observe("alpha");
    observe("alpha");
    observe("beta");
    await advance();
    expect(listen).toHaveBeenCalledTimes(1);
    expect(list.mock.calls.map(([bot]) => bot)).toEqual(["alpha", "beta"]);
    closeFirst();
    expect(unlisten).not.toHaveBeenCalled();

    list.mockResolvedValue(result("event"));
    changed("alpha");
    changed("alpha");
    changed("not-visible");
    await advance(100);
    expect(list.mock.calls.map(([bot]) => bot)).toEqual([
      "alpha",
      "beta",
      "alpha",
    ]);
    expect(state("alpha").connections?.[0].id).toBe("event");
    expect(state("beta").connections?.[0].id).toBe("initial");
  });

  it("does not lose an event while a read is in flight", async () => {
    let settle!: (outcome: ReturnType<typeof result>) => void;
    list.mockReturnValueOnce(new Promise((resolve) => (settle = resolve)));
    observe("alpha");
    await advance();
    changed("alpha");
    await advance(100);
    expect(list).toHaveBeenCalledTimes(1);

    list.mockResolvedValue(result("event"));
    settle(result("before-event"));
    await advance();
    await advance(100);
    expect(list).toHaveBeenCalledTimes(2);
    expect(state("alpha").connections?.[0].id).toBe("event");
  });

  it("does not replace a mutation result with a read that started earlier", async () => {
    let settle!: (outcome: ReturnType<typeof result>) => void;
    list.mockReturnValueOnce(new Promise((resolve) => (settle = resolve)));
    observe("alpha");
    await advance();
    setBotConnections("alpha", result("mutation").data.connections);
    settle(result("stale"));
    await advance();
    expect(state("alpha").connections?.[0].id).toBe("mutation");

    list.mockResolvedValue(result("receipt-after-mutation"));
    await advance(100);
    expect(state("alpha").connections?.[0].id).toBe("receipt-after-mutation");
  });

  it("does not fetch while hidden; showing the page catches up immediately", async () => {
    observe("alpha");
    await advance();
    page.hidden = true;
    changed("alpha");
    page.dispatchEvent(new Event("visibilitychange"));
    await advance(31_000);
    expect(list).toHaveBeenCalledTimes(1);

    list.mockResolvedValue(result("visible"));
    page.hidden = false;
    page.dispatchEvent(new Event("visibilitychange"));
    await advance(100);
    expect(list).toHaveBeenCalledTimes(2);
    expect(state("alpha").connections?.[0].id).toBe("visible");
  });

  it("falls back more slowly for healthy direct sources and keeps identical rows stable", async () => {
    list.mockImplementation(async (bot) => result(bot, bot === "direct"));
    observe("direct");
    observe("relay");
    await advance();
    const relayState = state("relay");
    await advance(5_000);
    expect(list.mock.calls.map(([bot]) => bot)).toEqual([
      "direct",
      "relay",
      "relay",
    ]);
    expect(state("relay")).toBe(relayState);
    await advance(25_000);
    expect(list.mock.calls.filter(([bot]) => bot === "direct")).toHaveLength(2);
  });

  it("unsubscribes even if listener registration finishes after unmount", async () => {
    let register!: (dispose: () => void) => void;
    listen.mockReturnValueOnce(new Promise((resolve) => (register = resolve)));
    const close = observe("alpha");
    close();
    register(unlisten);
    await advance();
    expect(unlisten).toHaveBeenCalledOnce();
    expect(list).not.toHaveBeenCalled();
  });

  it("drops the response of an observer that closed before reopening the same bot", async () => {
    let settle!: (outcome: ReturnType<typeof result>) => void;
    list.mockReturnValueOnce(new Promise((resolve) => (settle = resolve)));
    const close = observe("alpha");
    await advance();
    close();

    list.mockResolvedValue(result("reopened"));
    observe("alpha");
    await advance();
    expect(state("alpha").connections?.[0].id).toBe("reopened");
    settle(result("old observer"));
    await advance();
    expect(state("alpha").connections?.[0].id).toBe("reopened");
  });

  it("falls back to reads if event registration isn't available", async () => {
    listen.mockRejectedValueOnce(new Error("no event channel"));
    observe("alpha");
    await advance();
    expect(list).toHaveBeenCalledTimes(1);
    await advance(5000);
    expect(list).toHaveBeenCalledTimes(2);
  });
});
