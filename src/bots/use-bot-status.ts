import { isPending } from "@/bots/access-request-model";
import { useRunningCommands } from "@/bots/activity/use-running-commands";
import { botAnswering, threadOf, useBotChatStore } from "@/bots/bot-chat-store";
import { useBotPreviewStore } from "@/bots/bot-preview-store";
import { botSituation, type BotSituation } from "@/bots/bot-face";
import { botStatus } from "@/bots/bot-status";
import { inChatCore, useBotsStore } from "@/bots/bots-store";
import { useChatStore } from "@/chat/chat-store";
import { isRunningTool } from "@/chat/chat-transcript";
import { useNow } from "@/hooks/use-now";

/**
 * Where a bot stands, in one conversation or, without `chat`, in all of them. Null for a bot the
 * chat core does not run, which says it the old way.
 */
export function useBotStatus(botId: string | null, chat?: string) {
  const core = useBotsStore(
    (state) => botId !== null && inChatCore(state, botId),
  );
  const shown = core ? botId : null;
  const prefix = `bot:${botId}:`;
  const commands = useRunningCommands(shown).length;
  const unopened = useBotPreviewStore(
    (state) =>
      state.previews?.find((preview) => preview.bot === botId)?.pending,
  );
  const pending = useBotChatStore((state) => {
    const keys = chat
      ? [chat]
      : Object.keys(state.threads).filter((key) => key.startsWith(prefix));
    return keys
      .flatMap((key) => {
        const thread = threadOf(state, key);
        const rows = new Map(
          [...(thread.pendingRequests ?? []), ...(thread.messages ?? [])].map(
            (message) => [message.id, message],
          ),
        );
        return [...rows.values()];
      })
      .filter((message) => message.request && isPending(message.request))
      .length;
  });
  // A thread the screen has read answers for itself; the list speaks for the ones it has not.
  const waiting = useBotChatStore(
    (state) =>
      unopened?.filter(
        (key) => (!chat || key === chat) && !state.threads[key]?.messages,
      ).length ?? 0,
  );
  const status = useChatStore((state) =>
    botStatus(
      chat
        ? [chat]
        : Object.keys(state.transcripts).filter((id) => id.startsWith(prefix)),
      state.transcripts,
      state.workers,
      { pending: pending + waiting, commands },
    ),
  );
  return shown ? status : null;
}

/** The same for the avatar, of any bot: with tools, unread answers and how long it has been quiet. */
export function useBotSituation(botId: string): BotSituation {
  const status = useBotStatus(botId);
  const prefix = `bot:${botId}:`;
  const answering = useBotChatStore((state) => botAnswering(state, botId));
  const tool = useChatStore((state) =>
    Object.entries(state.transcripts).some(
      ([id, chat]) =>
        id.startsWith(prefix) && chat?.busy && isRunningTool(chat),
    ),
  );
  const unseen = useChatStore((state) =>
    Object.entries(state.unseen).some(
      ([id, unread]) => unread && id.startsWith(prefix),
    ),
  );
  const last = useBotPreviewStore((state) =>
    Math.max(
      0,
      ...(state.previews ?? [])
        .filter((preview) => preview.bot === botId)
        .map((preview) => preview.at),
    ),
  );
  // shortcut: a bot dozes off on the next tick, up to 30 s late.
  const now = useNow();
  return botSituation({
    status:
      status && status !== "ready" ? status : answering ? "working" : "ready",
    tool,
    unseen,
    quietFor: last > 0 ? now - last * 1000 : 0,
  });
}
