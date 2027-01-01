import { beforeEach, expect, test, vi } from "vitest";

import type { PinKey } from "@/bots/home-bots-store";

const KEY = "lynx.bots.pinned";
const load = async () => {
  vi.resetModules();
  return (await import("@/bots/home-bots-store")).useHomeBotsStore;
};

beforeEach(() => {
  const values = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => values.set(key, value),
    removeItem: (key: string) => values.delete(key),
  });
});

test("the first pins, bot ids alone, are kept", async () => {
  localStorage.setItem(KEY, JSON.stringify(["lead", "channel:eng"]));
  const store = await load();
  expect(store.getState().pinned).toEqual(["bot:lead", "channel:eng"]);
});

test("six at most, and a deleted bot takes no place", async () => {
  const keys = [1, 2, 3, 4, 5, 6, 7].map((n): PinKey => `bot:${n}`);
  const store = await load();
  for (const key of keys) store.getState().pin(key, keys);
  expect(store.getState().pinned).toEqual(keys.slice(0, 6));

  store.getState().pin("bot:7", keys.slice(1));
  expect(store.getState().pinned).toEqual(keys.slice(1));
  store.getState().unpin("bot:7");
  expect(JSON.parse(localStorage.getItem(KEY)!)).toEqual(keys.slice(1, 6));
});
