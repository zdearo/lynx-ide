import { expect, it, vi } from "vitest";
import type { BotMessagePreview } from "@/bindings";

const read = vi.hoisted(() => vi.fn());
vi.mock("@/bindings", () => ({ commands: { botsMessagePreviews: read } }));

import { useBotPreviewStore } from "@/bots/bot-preview-store";

const preview: BotMessagePreview = {
  bot: "lead",
  thread: "old",
  at: 10,
  author: "user",
  pending: [],
  text: "Preview",
};
const ok = (data: BotMessagePreview[]) => ({ status: "ok", data });

it("coalesces and reuses previews across sidebar mounts", async () => {
  const state = useBotPreviewStore.getState();
  state.invalidate("lead");
  read.mockReset().mockResolvedValue(ok([preview]));
  const pending = state.load('["lead"]');
  expect(state.load('["lead"]')).toBe(pending);
  await pending;
  await state.load('["lead"]');
  expect(read).toHaveBeenCalledTimes(1);
  expect(useBotPreviewStore.getState().previews).toEqual([preview]);
});

it("does not restore a deleted preview if an old read finishes last", async () => {
  const state = useBotPreviewStore.getState();
  state.invalidate("lead");
  read.mockReset().mockResolvedValueOnce(ok([preview]));
  await state.load('["lead"]');
  let finish: (data: ReturnType<typeof ok>) => void = () => undefined;
  read.mockReturnValueOnce(
    new Promise((resolve) => {
      finish = resolve;
    }),
  );
  const stale = state.load('["lead","new"]');
  state.invalidate("lead");
  expect(useBotPreviewStore.getState().previews).toEqual([]);
  read.mockResolvedValueOnce(ok([{ ...preview, thread: "current" }]));
  await state.load('["lead","new"]');
  finish(ok([preview]));
  await stale;
  expect(useBotPreviewStore.getState().previews?.[0]?.thread).toBe("current");
});
