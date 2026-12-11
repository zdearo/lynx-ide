import { useMemo } from "react";

import {
  isPending,
  visibleDecisionMessages,
} from "@/bots/access-request-model";
import { threadOf, useBotChatStore } from "@/bots/bot-chat-store";

export function useThreadDecisions(thread: string) {
  const messages = useBotChatStore((state) => threadOf(state, thread).messages);
  const pending = useBotChatStore(
    (state) => threadOf(state, thread).pendingRequests,
  );
  const draining = useBotChatStore((state) => threadOf(state, thread).draining);

  return useMemo(() => {
    const rows = new Map(
      [...(pending ?? []), ...(messages ?? [])]
        .filter((message) => message.request)
        .map((message) => [message.id, message]),
    );
    return visibleDecisionMessages([...rows.values()], draining).filter(
      (message) => message.request && isPending(message.request),
    );
  }, [messages, pending, draining]);
}
