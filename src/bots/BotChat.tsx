import { useEffect } from "react";
import { toast } from "sonner";

import type { BotSummary } from "@/bindings";
import { botThread, useBotChatStore } from "@/bots/bot-chat-store";
import { McpApprovalList } from "@/bots/mcp-approval/McpApprovalList";
import { shownThreadOf, useBotsStore } from "@/bots/bots-store";
import { Conversation } from "@/bots/Conversation";
import { errorMessage } from "@/lib/error-message";
import { copy } from "@/ui-copy";

/**
 * The conversation with one bot across the main area: the thread picked in the list.
 * Its workers are shown in the Agents side panel, not above the conversation.
 */
export function BotChat({
  bot,
  wideReplies = false,
}: {
  bot: BotSummary;
  wideReplies?: boolean;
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
          // The gate keeps a request in memory and the real thread id names it; the store key is not
          // sent to the app. Conversation is keyed by the thread, so this list is read again on a switch.
          approvals={
            <McpApprovalList
              botId={bot.id}
              conversation={{ kind: "thread", id: thread }}
              className="max-h-[min(9rem,35%)] shrink-0 overflow-y-auto px-6 pt-2"
            />
          }
        />
      </div>
    </div>
  );
}
