import { useCallback, useEffect, useMemo } from "react";
import { ArrowLeftIcon, StopIcon } from "@phosphor-icons/react";

import { BotAvatar } from "@/bots/BotAvatar";
import { useBotsStore } from "@/bots/bots-store";
import { botHost, useChatStore } from "@/chat/chat-store";
import { pairOf } from "@/chat/chat-transcript";
import { ChatView } from "@/chat/ChatView";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { copy } from "@/ui-copy";

/** What is open over a bot's conversation: a worker's, or what two bots wrote to each other. */
export function PrivateChat({ pair }: { pair: string }) {
  return pair.startsWith("worker-") ? (
    <WorkerChat session={pair} />
  ) : (
    <PairChat pair={pair} />
  );
}

/** A worker as a conversation of its own, for bots whose workers have no checkout here. */
function WorkerChat({ session }: { session: string }) {
  const worker = useChatStore((state) => state.workers[session]);
  const busy = useChatStore(
    (state) => state.transcripts[session]?.busy ?? false,
  );
  useEffect(() => {
    void useChatStore.getState().read(session);
  }, [session, worker]);
  if (!worker) return null;
  const mark = <AgentBrandIcon harness={worker.agent} className="size-5" />;

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex shrink-0 items-center gap-2 px-3 py-2">
        <TooltipIconButton
          autoFocus
          label={copy.bots.private.back}
          onClick={() => useChatStore.getState().closePrivate()}
        >
          <ArrowLeftIcon />
        </TooltipIconButton>
        <span aria-hidden="true">{mark}</span>
        <h2 className="min-w-0 flex-1 truncate text-ui font-medium">
          {worker.role}
        </h2>
        {busy && (
          <TooltipIconButton
            label={copy.chat.workers.stop(worker.role)}
            onClick={() => useChatStore.getState().stopWorker(session)}
          >
            <StopIcon />
          </TooltipIconButton>
        )}
      </header>
      <div className="min-h-0 flex-1">
        <ChatView bot={{ chat: session, name: worker.role, mark }} />
      </div>
    </div>
  );
}

/** What two bots wrote to each other. The person reads it and answers what they are asked. */
function PairChat({ pair }: { pair: string }) {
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
