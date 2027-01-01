import { useEffect, type ReactNode } from "react";
import { toast } from "sonner";

import type { BotSummary } from "@/bindings";
import { LiveBotAvatar } from "@/bots/LiveBotAvatar";
import { BotDecisions } from "@/bots/BotDecisions";
import { HostAsks } from "@/bots/HostAsks";
import { BotBrowserTabPanel } from "@/bots/browser-pause/BotBrowserTabPanel";
import { botThread, useBotChatStore } from "@/bots/bot-chat-store";
import {
  inChatCore,
  isHostBot,
  shownThreadOf,
  useBotsStore,
} from "@/bots/bots-store";
import { Conversation } from "@/bots/Conversation";
import { useChatStore } from "@/chat/chat-store";
import { ChatView } from "@/chat/ChatView";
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
  const core = useBotsStore((state) =>
    inChatCore(state, bot.id, shownThreadOf(state, bot.id)),
  );
  if (core) return <BotCoreChat bot={bot} approvals={approvals} />;
  return (
    <BotThreadChat bot={bot} wideReplies={wideReplies} approvals={approvals} />
  );
}

/** The same conversation as the chat's, with the bot's thread as its id. */
function BotCoreChat({
  bot,
  approvals,
}: {
  bot: BotSummary;
  approvals?: ReactNode;
}) {
  const loadThreads = useBotsStore((state) => state.loadThreads);
  const thread = useBotsStore((state) => shownThreadOf(state, bot.id));

  useEffect(() => {
    loadThreads(bot.id).catch((error: unknown) =>
      toast.error(copy.bots.threads.loadFailed, {
        description: errorMessage(error),
      }),
    );
  }, [bot.id, loadThreads]);
  useEffect(() => {
    if (!thread) return;
    const chats = useChatStore.getState();
    chats.showBot(botThread(bot.id, thread));
    void chats.openBot(bot.id, thread);
    return () => useChatStore.getState().showBot(undefined);
  }, [bot.id, thread]);

  const key = thread ? botThread(bot.id, thread) : "";

  if (thread === null) return null;
  return (
    <ChatView
      key={thread}
      bot={{
        chat: botThread(bot.id, thread),
        name: bot.name,
        mark: (
          <LiveBotAvatar
            name={bot.name}
            seed={bot.id}
            color={bot.color}
            size="xl"
            follow
          />
        ),
        extra: (
          <>
            {isHostBot(bot.id) ? (
              <HostAsks
                key={thread}
                bot={bot.id}
                chat={botThread(bot.id, thread)}
              />
            ) : (
              <>
                <BotDecisions bot={bot.id} thread={key} />
                {approvals}
                {/* In the conversation's column, over the composer. */}
                <div className="mx-auto w-full max-w-4xl shrink-0 [&>div]:px-4">
                  <BotBrowserTabPanel
                    key={`${bot.id}:${thread}`}
                    bot={bot.id}
                    thread={thread}
                  />
                </div>
              </>
            )}
          </>
        ),
      }}
    />
  );
}

function BotThreadChat({
  bot,
  wideReplies,
  approvals,
}: {
  bot: BotSummary;
  wideReplies: boolean;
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
