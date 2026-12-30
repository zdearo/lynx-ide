import type { WorktreeInfo } from "@/bindings";
import { useChatStore } from "@/chat/chat-store";
import { useTerminalStore } from "@/terminal/terminal-store";

import { projectSessions } from "./project-sessions";

/** Every session of these worktrees. */
export function useSessions(worktrees: WorktreeInfo[]) {
  const chats = useChatStore((state) => state.chats);
  const transcripts = useChatStore((state) => state.transcripts);
  const agents = useChatStore((state) => state.agents);
  const terminals = useTerminalStore((state) => state.sessions);
  const unseen = useChatStore((state) => state.unseen);
  const workers = useChatStore((state) => state.workers);
  return projectSessions(
    worktrees,
    chats,
    transcripts,
    agents,
    terminals,
    unseen,
    workers,
  );
}
