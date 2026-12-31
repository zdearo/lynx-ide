import { useBotsStore } from "@/bots/bots-store";
import {
  MAX_PINS,
  useHomeBotsStore,
  type PinKey,
} from "@/bots/home-bots-store";

/** The pins that still point at something, and whether there is room for one more. */
export function usePins() {
  const pinned = useHomeBotsStore((state) => state.pinned);
  const bots = useBotsStore((state) => state.bots);
  const channels = useBotsStore((state) => state.channels);
  // A list not read yet cannot say a pin is gone.
  const live: PinKey[] = [
    ...(bots?.map((bot): PinKey => `bot:${bot.id}`) ??
      pinned.filter((key) => key.startsWith("bot:"))),
    ...(channels?.map((channel): PinKey => `channel:${channel.id}`) ??
      pinned.filter((key) => key.startsWith("channel:"))),
  ];
  const shown = pinned.filter((key) => live.includes(key));
  return {
    shown,
    full: shown.length >= MAX_PINS,
    pin: (key: PinKey) => useHomeBotsStore.getState().pin(key, live),
    unpin: useHomeBotsStore.getState().unpin,
  };
}
