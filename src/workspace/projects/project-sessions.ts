import type { HarnessId, TerminalInfo, WorktreeInfo } from "@/bindings";
import type { Chat } from "@/chat/chat-store";
import { isAsking, type Transcript } from "@/chat/chat-transcript";
import { tabTitles } from "@/terminal/terminal-tab-title";

export interface ProjectSession {
  kind: "chat" | "terminal";
  id: string;
  worktree: string;
  /** The branch, for a session outside the project's original worktree. */
  branch: string | null;
  title: string;
  /** Null for a plain shell. */
  harness: HarnessId | null;
  status: "working" | "needsYou" | "done" | null;
  startedAt: number;
  /** Working, waiting, done, or a terminal whose process runs. */
  active: boolean;
}

function chatStatus(transcript: Transcript | undefined, unseen?: boolean) {
  if (transcript?.items.some(isAsking)) return "needsYou";
  if (transcript?.busy) return "working";
  return unseen ? "done" : null;
}

/** A project's conversations and terminals in the order they started, so rows do not jump. */
export function projectSessions(
  worktrees: readonly WorktreeInfo[],
  chats: readonly Chat[],
  transcripts: Readonly<Record<string, Transcript | undefined>>,
  agents: Readonly<Record<string, HarnessId | undefined>>,
  terminals: readonly TerminalInfo[],
  unseen: Readonly<Record<string, boolean | undefined>> = {},
): ProjectSession[] {
  return worktrees
    .flatMap((worktree) => {
      const branch = worktree.isMain
        ? null
        : (worktree.branch ?? worktree.name);
      const place = { worktree: worktree.path, branch };
      const own = terminals.filter((s) => s.worktreePath === worktree.path);
      const titles = tabTitles(own);
      return [
        ...chats
          .filter((chat) => chat.worktree === worktree.path)
          .map((chat): ProjectSession => {
            const transcript = transcripts[chat.id];
            const status = chatStatus(transcript, unseen[chat.id]);
            return {
              ...place,
              kind: "chat",
              id: chat.id,
              title: chat.title,
              harness: agents[chat.id] ?? "opencode",
              status,
              active: status !== null,
              startedAt: chat.startedAt,
            };
          }),
        ...own.map((session): ProjectSession => {
          const status = session.agentStatus;
          return {
            ...place,
            kind: "terminal",
            id: session.id,
            title: session.title ?? titles.get(session.id) ?? session.shell,
            harness: session.harness,
            status:
              status === "working" || status === "needsYou" || status === "done"
                ? status
                : null,
            startedAt: session.startedAt,
            active: session.running,
          };
        }),
      ];
    })
    .sort((a, b) => a.startedAt - b.startedAt);
}
