import { create } from "zustand";

import { commands, type HostAsk } from "@/bindings";
import { unwrap } from "@/lib/ipc-result";

export interface InboxHostAsk {
  /** The conversation on screen it waits in. */
  chat: string;
  bot: string;
  /** The label of the bot's session, when it is not the conversation's: a channel member's. */
  session?: string;
}

/** Where a request of a host's bot waits; the host names its sessions without the host. */
export function hostAskPlace(bot: string, ask: HostAsk): InboxHostAsk {
  const thread = ask.session.slice(ask.session.lastIndexOf(":") + 1);
  if (!thread.startsWith("ch-")) return { bot, chat: `bot:${bot}:${thread}` };
  const id = thread.slice(3);
  // A channel this computer keeps, which the host knows as `desk.<id>`.
  const chat = id.startsWith("desk.")
    ? `channel:${id.slice(5)}`
    : `channel:${id}${bot.slice(bot.indexOf("@"))}`;
  return { bot, chat, session: thread };
}

/** What bots of hosts asked for, read again when `key` changes. */
export const useHostAsksStore = create<{
  key: string;
  asks: InboxHostAsk[];
  load: (key: string, bots: readonly string[]) => Promise<void>;
}>((set, get) => ({
  key: "",
  asks: [],
  async load(key, bots) {
    if (key === get().key) return;
    set({ key });
    const found = await Promise.all(
      bots.map((bot) =>
        unwrap(commands.botsHostAsks(bot)).then(
          (asks) => asks.map((ask) => hostAskPlace(bot, ask)),
          // Out of reach: its conversation says so.
          () => [],
        ),
      ),
    );
    if (key !== get().key) return;
    // Two asks of one conversation are answered together.
    const byChat = new Map(found.flat().map((ask) => [ask.chat, ask]));
    set({ asks: [...byChat.values()] });
  },
}));
