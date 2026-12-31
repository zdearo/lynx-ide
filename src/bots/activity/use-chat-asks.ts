import { useMemo } from "react";

import { permissionPhrase } from "@/chat/activity-phrase";
import { useChatStore } from "@/chat/chat-store";

/** The permissions and questions a bot's thread or a channel, or a worker of it, is waiting on in the chat. */
export function useChatAsks(chat: string) {
  const transcripts = useChatStore((state) => state.transcripts);
  const workers = useChatStore((state) => state.workers);
  return useMemo(() => {
    if (!/^(bot|channel):/.test(chat)) return [];
    const own = Object.entries(workers)
      .filter(([, worker]) => worker?.parent === chat)
      .map(([session]) => session);
    return [chat, ...own].flatMap((session) =>
      (transcripts[session]?.items ?? []).flatMap((item) => {
        if (item.kind === "permission")
          return {
            chat: session,
            id: item.id,
            label: permissionPhrase(item.tool),
          };
        if (item.kind === "question")
          return {
            chat: session,
            id: item.id,
            label: item.questions[0]?.question ?? "",
          };
        return [];
      }),
    );
  }, [chat, transcripts, workers]);
}
