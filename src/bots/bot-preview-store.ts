import { create } from "zustand";

import { commands, type BotMessagePreview } from "@/bindings";
import { unwrap } from "@/lib/ipc-result";

interface BotPreviewState {
  previews: BotMessagePreview[] | null;
  revision: number;
  load: (bots: string) => Promise<void>;
  invalidate: (bot: string) => void;
}

/** Recent saved previews survive tab changes. BotRow overlays messages received live. */
export const useBotPreviewStore = create<BotPreviewState>((set, get) => {
  let saved: { bots: string; at: number } | undefined;
  let request: { bots: string; result: Promise<void> } | undefined;
  return {
    previews: null,
    revision: 0,
    load(bots) {
      if (request?.bots === bots) return request.result;
      // A result for a different bot list must not win after returning to a cached list.
      request = undefined;
      if (saved?.bots === bots && Date.now() - saved.at < 60_000)
        return Promise.resolve();

      const result = unwrap(commands.botsMessagePreviews())
        .then((previews) => {
          if (request?.result !== result) return;
          saved = { bots, at: Date.now() };
          set({ previews });
        })
        .finally(() => {
          if (request?.result === result) request = undefined;
        });
      request = { bots, result };
      return result;
    },
    invalidate(bot) {
      saved = undefined;
      request = undefined;
      set({
        previews:
          get().previews?.filter((preview) => preview.bot !== bot) ?? null,
        revision: get().revision + 1,
      });
    },
  };
});
