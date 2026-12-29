import { create } from "zustand";

import { useBotsStore } from "@/bots/bots-store";

export const MAX_PINNED_BOTS = 3;
const KEY = "lynx.bots.pinned";

function read(): string[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(saved)
      ? saved.filter((id) => typeof id === "string").slice(0, MAX_PINNED_BOTS)
      : [];
  } catch {
    return [];
  }
}

interface HomeBotsState {
  pinned: string[];
  /** A pinned bot's chat is in the centre, with Home still beside it. */
  open: boolean;
  /** Pins the bot, or unpins it. Nothing past the limit. */
  toggle: (id: string) => void;
  show: (id: string) => void;
  /** Something else of Home was picked. */
  leave: () => void;
}

export const useHomeBotsStore = create<HomeBotsState>((set, get) => ({
  pinned: read(),
  open: false,

  toggle(id) {
    const { pinned } = get();
    const next = pinned.includes(id)
      ? pinned.filter((entry) => entry !== id)
      : [...pinned, id].slice(0, MAX_PINNED_BOTS);
    set({ pinned: next });
    try {
      localStorage.setItem(KEY, JSON.stringify(next));
    } catch {
      // Not remembering is fine.
    }
  },

  show(id) {
    useBotsStore.getState().select(id);
    set({ open: true });
  },

  leave: () => set({ open: false }),
}));
