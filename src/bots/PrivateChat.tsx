import { useCallback, useEffect, useMemo } from "react";
import { ArrowLeftIcon, StopIcon } from "@phosphor-icons/react";

import { BotAvatar } from "@/bots/BotAvatar";
import { useBotsStore } from "@/bots/bots-store";
import { botHost, useChatStore } from "@/chat/chat-store";
import { pairOf } from "@/chat/chat-transcript";
import { ChatView } from "@/chat/ChatView";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { copy } from "@/ui-copy";

/** What two bots wrote to each other. The person reads it and answers what they are asked. */
export function PrivateChat({ pair }: { pair: string }) {
  const chat = `channel:${pair}`;
  const bots = useBotsStore((state) => state.bots);
  const busy = useChatStore((state) => state.transcripts[chat]?.busy ?? false);
  const text = copy.bots.private;

  useEffect(() => {
    const chats = useChatStore.getState();
    const before = chats.shownBot;
    chats.showBot(chat);
    void chats.openChannel(pair);
    return () => useChatStore.getState().showBot(before);
  }, [chat, pair]);

  const voice = useCallback(
    (id: string, speaking = false) => {
      const bot = bots?.find((entry) => entry.id === id);
      const name = bot?.name ?? id;
      return {
        name,
        mark: (
          <BotAvatar
            name={name}
            seed={id}
            color={bot?.color ?? "graphite"}
            situation={speaking ? "thinking" : "ready"}
          />
        ),
      };
    },
    [bots],
  );
  const members = useMemo(() => pairOf(pair) ?? [], [pair]);
  const name = text.title(...(members.map(botHost.name) as [string, string]));

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex shrink-0 items-center gap-2 px-3 py-2">
        <TooltipIconButton
          autoFocus
          label={text.back}
          onClick={() => useChatStore.getState().closePrivate()}
        >
          <ArrowLeftIcon />
        </TooltipIconButton>
        <span aria-hidden="true" className="flex gap-1">
          {members.map((id) => (
            <span key={id}>{voice(id).mark}</span>
          ))}
        </span>
        <h2 className="min-w-0 flex-1 truncate text-ui font-medium">{name}</h2>
        {busy && (
          <TooltipIconButton
            label={copy.bots.chat.stop}
            onClick={() => useChatStore.getState().stop(chat)}
          >
            <StopIcon />
          </TooltipIconButton>
        )}
      </header>
      <div className="min-h-0 flex-1">
        <ChatView bot={{ chat, name, mark: null, voice, readOnly: true }} />
      </div>
    </div>
  );
}
