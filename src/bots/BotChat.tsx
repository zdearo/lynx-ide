import { useEffect, type ReactNode } from "react";
import { toast } from "sonner";

import type { BotSummary } from "@/bindings";
import { BotBrowserTabPanel } from "@/bots/browser-pause/BotBrowserTabPanel";
import { botThread, useBotChatStore } from "@/bots/bot-chat-store";
import { shownThreadOf, useBotsStore } from "@/bots/bots-store";
import { Conversation } from "@/bots/Conversation";
import { errorMessage } from "@/lib/error-message";
import { copy } from "@/ui-copy";

/**
 * The conversation with one bot across the main area: the thread picked in the list.
 * The work inspector sits outside this conversation and never moves the composer.
 */
export function BotChat({
  bot,
  wideReplies = false,
  approvals,
}: {
  bot: BotSummary;
  wideReplies?: boolean;
  approvals?: ReactNode;
}) {
  const text = copy.bots.chat;
  const loadThreads = useBotsStore((state) => state.loadThreads);
  const thread = useBotsStore((state) => shownThreadOf(state, bot.id));
  const key = thread ? botThread(bot.id, thread) : null;
  // Whether the bot is writing here. When it stops, the list is read again: the first message of a
  // thread has just given it its title, and the thread is now the most recently active.
  const writing = useBotChatStore((state) =>
    key === null ? false : (state.threads[key]?.thinking ?? false),
  );

  useEffect(() => {
    if (writing) return;
    loadThreads(bot.id).catch((error: unknown) =>
      toast.error(copy.bots.threads.loadFailed, {
        description: errorMessage(error),
      }),
    );
  }, [bot.id, loadThreads, writing]);

  if (key === null || thread === null) return null;
  return (
    <div className="relative flex h-full min-h-0">
      <div className="h-full min-w-0 flex-1">
        <Conversation
          boundedHistory
          key={key}
          thread={key}
          label={text.log(bot.name)}
          placeholder={text.placeholder(bot.name)}
          empty={text.empty(bot.name)}
          loadFailed={text.loadFailed}
          botOf={() => bot}
          wideReplies={wideReplies}
          approvals={
            <>
              {approvals}
              <BotBrowserTabPanel
                key={`${bot.id}:${thread}`}
                bot={bot.id}
                thread={thread}
              />
            </>
          }
        />
      </div>
    </div>
  );
}
