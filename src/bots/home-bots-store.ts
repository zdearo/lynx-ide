import { create } from "zustand";

import { useBotsStore } from "@/bots/bots-store";
import type { NavigationViewId } from "@/navigation/navigation-store";

export const MAX_PINS = 6;
const KEY = "lynx.bots.pinned";

/** What Home keeps at hand: `bot:<id>` or `channel:<id>`. */
export type PinKey = `bot:${string}` | `channel:${string}`;

function read(): PinKey[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    if (!Array.isArray(saved)) return [];
    return (
      saved
        .filter((key): key is string => typeof key === "string")
        // The first pins were bot ids alone.
        .map((key) => (key.includes(":") ? key : `bot:${key}`) as PinKey)
        .slice(0, MAX_PINS)
    );
  } catch {
    return [];
  }
}

function write(pinned: PinKey[]) {
  try {
    localStorage.setItem(KEY, JSON.stringify(pinned));
  } catch {
    // Not remembering is fine.
  }
}

interface HomeBotsState {
  pinned: PinKey[];
  /** `live` is what still exists: a deleted bot's pin is dropped and takes no place. */
  pin: (key: PinKey, live: readonly PinKey[]) => void;
  unpin: (key: PinKey) => void;
  /** A bot's or a channel's chat is in the centre, with Home still beside it. */
  open: boolean;
  show: (id: string) => void;
  showChannel: (id: string) => void;
  /** Something else of Home was picked. */
  leave: () => void;
}

/** A bot's or a channel's chat is what the centre shows in this view. */
export const botOnScreen = (view: NavigationViewId, open: boolean) =>
  view === "bots" || (view === "projects" && open);

export const useHomeBotsStore = create<HomeBotsState>((set, get) => ({
  pinned: read(),
  open: false,

  pin(key, live) {
    const kept = get().pinned.filter((entry) => live.includes(entry));
    if (kept.includes(key) || kept.length >= MAX_PINS) return;
    const pinned = [...kept, key];
    set({ pinned });
    write(pinned);
  },

  unpin(key) {
    const pinned = get().pinned.filter((entry) => entry !== key);
    set({ pinned });
    write(pinned);
  },

  show(id) {
    useBotsStore.getState().select(id);
    set({ open: true });
  },

  showChannel(id) {
    useBotsStore.getState().selectChannel(id);
    set({ open: true });
  },

  leave: () => set({ open: false }),
}));
