import { useSyncExternalStore } from "react";
import { ArrowLeftIcon, ArrowRightIcon } from "@phosphor-icons/react";

import { botHost, useChatStore } from "@/chat/chat-store";
import { copy } from "@/ui-copy";

/**
 * Says that `bot`, whose conversation this is, wrote to `peer` or heard from it. The words stay in
 * their private conversation, which a click opens over `over`.
 */
export function PrivateMarker({
  over,
  bot,
  peer,
  sent,
}: {
  over: string;
  bot: string;
  peer: string;
  sent: boolean;
}) {
  // The list may arrive after the conversation is drawn.
  useSyncExternalStore(botHost.subscribe, botHost.bots, botHost.bots);
  const text = copy.bots.private;
  const names = [botHost.name(bot), botHost.name(peer)] as const;
  const Arrow = sent ? ArrowRightIcon : ArrowLeftIcon;
  return (
    <button
      type="button"
      onClick={() => useChatStore.getState().openPrivate(over, [bot, peer])}
      aria-label={(sent ? text.sent : text.received)(...names)}
      className="flex h-7 items-center gap-2 justify-self-center rounded-md bg-muted/40 px-3 text-nested text-muted-foreground outline-none hover:bg-muted hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
    >
      {botHost.face(bot)}
      <span className="truncate">{names[0]}</span>
      <Arrow aria-hidden className="size-3.5 shrink-0" />
      {botHost.face(peer)}
      <span className="truncate">{names[1]}</span>
    </button>
  );
}
