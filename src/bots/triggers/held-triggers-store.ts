import { create } from "zustand";

import { commands, events, type HeldTrigger } from "@/bindings";
import { unwrap } from "@/lib/ipc-result";

let listening = false;

/** Automated runs that wait for the person, across bots. */
export const useHeldTriggerStore = create<{
  held: HeldTrigger[];
  load: () => Promise<void>;
  decide: (item: HeldTrigger, action: "run" | "dismiss") => Promise<void>;
}>((set, get) => ({
  held: [],
  async load() {
    if (!listening) {
      listening = true;
      // The runner says so when it holds one.
      void events.botConnectionsChanged.listen(() => void get().load());
      // A host's daemon cannot say so.
      setInterval(() => void get().load(), 60_000);
    }
    set({ held: await unwrap(commands.botsHeldTriggers()) });
  },
  async decide({ bot, id }, action) {
    await unwrap(commands.botsTriggers(bot, { action, id }));
    await get().load();
  },
}));
