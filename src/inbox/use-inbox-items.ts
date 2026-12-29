import { useMemo } from "react";

import { useChatStore } from "@/chat/chat-store";
import { inboxItems } from "@/inbox/inbox-items";
import { useTerminalStore } from "@/terminal/terminal-store";
import { useWorkspaceStore } from "@/workspace/workspace-store";

export function useInboxItems() {
  const sessions = useTerminalStore((state) => state.sessions);
  const chats = useChatStore((state) => state.byWorktree);
  const chatAgents = useChatStore((state) => state.agents);
  const repos = useWorkspaceStore((state) => state.repos);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  return useMemo(
    () => inboxItems(sessions, chats, repos, worktrees, chatAgents),
    [sessions, chats, repos, worktrees, chatAgents],
  );
}
