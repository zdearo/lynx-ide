import type { WorktreeInfo } from "@/bindings";
import { useBotsStore } from "@/bots/bots-store";
import { botOfChat, channelOfChat, useChatStore } from "@/chat/chat-store";
import { useTerminalStore } from "@/terminal/terminal-store";

import { projectSessions } from "./project-sessions";

/** The bot or channel behind a worker's conversation, when one asked for it. */
export function useAskedBy() {
  const bots = useBotsStore((state) => state.bots);
  const channels = useBotsStore((state) => state.channels);
  return (parent: string) => {
    const bot = botOfChat(parent);
    if (bot) return bots?.find((one) => one.id === bot)?.name ?? bot;
    const channel = channelOfChat(parent);
    return channel
      ? `#${channels?.find((one) => one.id === channel)?.name ?? channel}`
      : undefined;
  };
}

/** Every session of these worktrees; archived ones only when asked. */
export function useSessions(worktrees: WorktreeInfo[], withArchived = false) {
  const chats = useChatStore((state) => state.chats);
  const transcripts = useChatStore((state) => state.transcripts);
  const agents = useChatStore((state) => state.agents);
  const terminals = useTerminalStore((state) => state.sessions);
  const unseen = useChatStore((state) => state.unseen);
  const workers = useChatStore((state) => state.workers);
  const askedBy = useAskedBy();
  return projectSessions(
    worktrees,
    chats,
    transcripts,
    agents,
    terminals,
    unseen,
    workers,
    askedBy,
    withArchived,
  );
}
