import { create } from "zustand";

import { commands, events } from "@/bindings";
import { unwrap } from "@/lib/ipc-result";

let listening = false;

/** Private conversations between bots that reached their limit and wait for the person. */
export const usePrivateLimitStore = create<{
  pairs: string[];
  load: () => Promise<void>;
}>((set, get) => ({
  pairs: [],
  async load() {
    if (!listening) {
      listening = true;
      void events.botPrivateChanged.listen(() => void get().load());
    }
    set({ pairs: await unwrap(commands.botsPrivateStopped()) });
  },
}));
