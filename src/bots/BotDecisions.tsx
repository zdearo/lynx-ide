import { useEffect, useRef } from "react";
import { toast } from "sonner";

import type { ChatMessage } from "@/bindings";
import { refreshesBotsAfter } from "@/bots/access-request-model";
import { AccessRequestCard } from "@/bots/AccessRequestCard";
import { useDecisionNavigation } from "@/bots/activity/decision-navigation";
import { useThreadDecisions } from "@/bots/activity/use-thread-decisions";
import { useBotChatStore } from "@/bots/bot-chat-store";
import { useBotPreviewStore } from "@/bots/bot-preview-store";
import { useBotsStore } from "@/bots/bots-store";
import { errorMessage } from "@/lib/error-message";
import { copy } from "@/ui-copy";

/**
 * The cards of the `bot_*` tools that wait for the person. Their requests are still kept in the
 * bot's thread, so they are read from it and drawn above the composer.
 */
export function BotDecisions({ bot, thread }: { bot: string; thread: string }) {
  const list = useRef<HTMLDivElement>(null);
  const decisions = useThreadDecisions(thread);
  const deciding = useBotChatStore((state) => state.threads[thread]?.deciding);

  useEffect(() => {
    useBotChatStore
      .getState()
      .ensureHistory(thread)
      .catch((error: unknown) =>
        toast.error(copy.bots.chat.loadFailed, {
          description: errorMessage(error),
        }),
      );
  }, [thread]);
  useEffect(
    () =>
      useDecisionNavigation.subscribe(({ target }) => {
        if (target?.thread !== thread) return;
        useDecisionNavigation.setState({ target: null });
        list.current
          ?.querySelector(`[data-bot-decision="${CSS.escape(target.message)}"]`)
          ?.scrollIntoView({ block: "nearest" });
      }),
    [thread],
  );

  const decide = (message: ChatMessage, approve: boolean) =>
    void useBotChatStore
      .getState()
      .decideAccess(thread, bot, message.id, approve)
      .catch((error: unknown) =>
        toast.error(copy.bots.access.failed, {
          description: errorMessage(error),
        }),
      )
      .finally(() => {
        // The list of who waits for the person is read again.
        useBotPreviewStore.getState().invalidate(bot);
        if (refreshesBotsAfter(message.request, approve))
          void useBotsStore
            .getState()
            .load()
            .catch(() => undefined);
      });

  if (decisions.length === 0) return null;
  return (
    <div
      ref={list}
      className="mx-auto grid max-h-[50%] w-full max-w-4xl shrink-0 grid-cols-1 gap-2 overflow-y-auto px-4"
    >
      {decisions.map(
        (message) =>
          message.request && (
            <div key={message.id} data-bot-decision={message.id}>
              <AccessRequestCard
                request={message.request}
                reason={message.text}
                busy={deciding?.[message.id] === true}
                onDecide={(approve) => decide(message, approve)}
              />
            </div>
          ),
      )}
    </div>
  );
}
