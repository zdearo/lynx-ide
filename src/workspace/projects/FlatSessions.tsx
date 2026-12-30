import type { Repo, WorktreeInfo } from "@/bindings";
import { useChatStore } from "@/chat/chat-store";
import { useTerminalStore } from "@/terminal/terminal-store";
import { copy } from "@/ui-copy";

import { projectSessions, type ProjectSession } from "./project-sessions";
import { SessionRows } from "./SessionList";

const STATUSES = ["needsYou", "working", "done", null] as const;

/** The workspace's sessions without the project tree: all together, or by what they need. */
export function FlatSessions({
  repos,
  worktrees,
  byStatus,
}: {
  repos: readonly Repo[];
  worktrees: Record<string, WorktreeInfo[]>;
  byStatus: boolean;
}) {
  const chats = useChatStore((state) => state.chats);
  const transcripts = useChatStore((state) => state.transcripts);
  const workers = useChatStore((state) => state.workers);
  const agents = useChatStore((state) => state.agents);
  const terminals = useTerminalStore((state) => state.sessions);
  const rows = repos
    .flatMap((repo) =>
      projectSessions(
        worktrees[repo.id] ?? [],
        chats,
        transcripts,
        agents,
        terminals,
        {},
        workers,
      ).map((row) => ({ ...row, project: repo.name })),
    )
    .sort((a, b) => a.startedAt - b.startedAt);

  if (rows.length === 0)
    return (
      <li className="px-1.5 text-meta text-muted-foreground">
        {copy.sessions.none}
      </li>
    );
  if (!byStatus)
    return (
      <li>
        <SessionRows rows={rows} />
      </li>
    );
  return STATUSES.map((status) => {
    const own = rows.filter((row: ProjectSession) => row.status === status);
    if (own.length === 0) return null;
    return (
      <li key={status ?? "idle"}>
        <h4 className="flex h-7 items-center px-1.5 text-meta text-muted-foreground">
          {status ? copy.sessions.status[status] : copy.sessions.idle}
        </h4>
        <SessionRows rows={own} />
      </li>
    );
  });
}
