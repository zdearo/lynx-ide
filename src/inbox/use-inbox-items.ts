import { useMemo } from "react";

import { useChatStore } from "@/chat/chat-store";
import { inboxItems } from "@/inbox/inbox-items";
import { useTerminalStore } from "@/terminal/terminal-store";
import { useWorkspaceStore } from "@/workspace/workspace-store";

export function useInboxItems() {
  const sessions = useTerminalStore((state) => state.sessions);
  const chats = useChatStore((state) => state.chats);
  const transcripts = useChatStore((state) => state.transcripts);
  const agents = useChatStore((state) => state.agents);
  const unseen = useChatStore((state) => state.unseen);
  const repos = useWorkspaceStore((state) => state.repos);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  return useMemo(
    () =>
      inboxItems(
        sessions,
        chats.map((chat) => ({
          ...chat,
          agent: agents[chat.id] ?? "opencode",
          transcript: transcripts[chat.id],
          unseen: unseen[chat.id],
        })),
        repos,
        worktrees,
      ),
    [sessions, chats, transcripts, agents, unseen, repos, worktrees],
  );
}
