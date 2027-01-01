import { useEffect, useMemo } from "react";

import { useBotPreviewStore } from "@/bots/bot-preview-store";
import { isHostBot, useBotsStore } from "@/bots/bots-store";
import { usePrivateLimitStore } from "@/bots/private-limit-store";
import { useHeldTriggerStore } from "@/bots/triggers/held-triggers-store";
import {
  botHost,
  botOfChat,
  channelOfChat,
  useChatStore,
} from "@/chat/chat-store";
import { pairOf } from "@/chat/chat-transcript";
import { useHostAsksStore } from "@/inbox/host-asks-store";
import { inboxItems, type InboxItem } from "@/inbox/inbox-items";
import { useTerminalStore } from "@/terminal/terminal-store";
import { copy } from "@/ui-copy";
import { useWorkspaceStore } from "@/workspace/workspace-store";

export function useInboxItems() {
  const sessions = useTerminalStore((state) => state.sessions);
  const chats = useChatStore((state) => state.chats);
  const transcripts = useChatStore((state) => state.transcripts);
  const agents = useChatStore((state) => state.agents);
  const unseen = useChatStore((state) => state.unseen);
  const bots = useBotsStore((state) => state.bots);
  const workers = useChatStore((state) => state.workers);
  const previews = useBotPreviewStore((state) => state.previews);
  const revision = useBotPreviewStore((state) => state.revision);
  const listed = bots?.length
    ? JSON.stringify(bots.map(({ id }) => id).sort())
    : null;
  // Read here, since the inbox counts them whatever panel is open.
  useEffect(() => {
    if (listed === null) return;
    void useBotPreviewStore
      .getState()
      .load(listed)
      .catch(() => {
        // Live messages still supply previews if a saved read fails.
      });
  }, [listed, revision]);
  const stopped = usePrivateLimitStore((state) => state.pairs);
  useEffect(() => {
    void usePrivateLimitStore
      .getState()
      .load()
      .catch(() => {
        // The next change says it again.
      });
  }, []);
  const held = useHeldTriggerStore((state) => state.held);
  useEffect(() => {
    void useHeldTriggerStore
      .getState()
      .load()
      .catch(() => {
        // The runner says again when it holds another.
      });
  }, []);
  // A host's bot asks by a tool call, so its asks are read again as its turns end. Only bots whose
  // host is already being read are asked.
  const hostKey = useChatStore((state) =>
    (bots ?? [])
      .filter((bot) => isHostBot(bot.id))
      .map((bot) => {
        const open = Object.entries(state.transcripts).filter(([id]) =>
          id.startsWith(`bot:${bot.id}:`),
        );
        const pending = previews?.find((entry) => entry.bot === bot.id);
        if (!open.length && !pending?.pending.length) return "";
        const turns = open.map(([id, turn]) => `${id}=${turn?.busy}`);
        return `${bot.id} ${turns.join(",")} ${pending?.pending.join(",")}`;
      })
      .filter(Boolean)
      .join("\n"),
  );
  useEffect(() => {
    const asked = hostKey.split("\n").flatMap((line) => line.split(" ", 1));
    void useHostAsksStore
      .getState()
      .load(`${revision}\n${hostKey}`, asked.filter(Boolean));
  }, [hostKey, revision]);
  const hostAsks = useHostAsksStore((state) => state.asks);
  const repos = useWorkspaceStore((state) => state.repos);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  return useMemo(() => {
    const botName = (id: string) =>
      bots?.find((entry) => entry.id === id)?.name ?? id;
    const placeOf = (id: string) => {
      const bot = botOfChat(id);
      if (bot) return botName(bot);
      const channel = channelOfChat(id);
      if (!channel) return undefined;
      const name = botHost.channelName(channel);
      return pairOf(channel) ? name : `#${name}`;
    };
    const items = inboxItems(
      sessions,
      [
        ...chats
          .filter((chat) => !chat.archived)
          .map((chat) => ({
            ...chat,
            agent: agents[chat.id] ?? "opencode",
            transcript: transcripts[chat.id],
            unseen: unseen[chat.id],
          })),
        ...Object.keys(transcripts).flatMap((id) => {
          const place = placeOf(id);
          return place
            ? [
                {
                  id,
                  worktree: "",
                  agent: "claude" as const,
                  place,
                  transcript: transcripts[id],
                  unseen: unseen[id],
                },
              ]
            : [];
        }),
        // A worker's question or permission waits like its conversation's own.
        ...Object.entries(workers).flatMap(([id, worker]) => {
          if (!worker) return [];
          const parent = chats.find((chat) => chat.id === worker.parent);
          const from = placeOf(worker.parent);
          return [
            {
              id,
              worktree: parent?.worktree ?? worker.worktree ?? "",
              agent: worker.agent,
              place: from ? `${from} / ${worker.role}` : undefined,
              transcript: transcripts[id],
              origin: worker.parent,
            },
          ];
        }),
      ],
      repos,
      worktrees,
    );
    const card = (bot: string, chat: string): InboxItem => ({
      key: `request:${chat}`,
      kind: "needsYou",
      worktree: "",
      place: botName(bot),
      harness: "claude",
      title: null,
      chatId: chat,
      decisions: true,
    });
    // A host's permissions and questions are read with its conversations and listed themselves.
    const cards = [
      ...(previews ?? [])
        .filter((preview) => !isHostBot(preview.bot))
        .flatMap((preview) =>
          preview.pending.map((thread) => card(preview.bot, thread)),
        ),
      ...hostAsks.map((ask) => ({
        ...card(ask.bot, ask.chat),
        hostAsk: ask,
      })),
    ];
    const waiting: InboxItem[] = held.map((run) => ({
      key: `trigger:${run.id}`,
      kind: "needsYou",
      worktree: "",
      place: botName(run.bot),
      harness: "claude",
      title: run.name,
      held: run,
    }));
    const limits: InboxItem[] = stopped.map((pair) => ({
      key: `private:${pair}`,
      kind: "needsYou",
      worktree: "",
      place: botHost.channelName(pair),
      harness: "claude",
      title: copy.inbox.privateLimit.title,
      chatId: `channel:${pair}`,
      limit: true,
    }));
    return [...limits, ...waiting, ...cards, ...items];
  }, [
    sessions,
    chats,
    transcripts,
    agents,
    unseen,
    workers,
    previews,
    hostAsks,
    held,
    stopped,
    repos,
    worktrees,
    bots,
  ]);
}
