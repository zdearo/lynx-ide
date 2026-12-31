import { useState } from "react";
import { TerminalWindowIcon } from "@phosphor-icons/react";

import { threadAge } from "@/bots/thread-age";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { copy } from "@/ui-copy";
import { ownerOfWorktree } from "@/windows/window-ownership";
import { useWindowStore } from "@/windows/window-store";
import { finishedWorker } from "@/workspace/projects/project-sessions";
import { showSession } from "@/workspace/projects/SessionList";
import { useSessions } from "@/workspace/projects/use-project-sessions";
import { useWorkspaceStore } from "@/workspace/workspace-store";

/** The chosen project's latest sessions, to carry on with one instead of starting. */
export function RecentSessions({ worktree }: { worktree: string }) {
  const repos = useWorkspaceStore((state) => state.repos);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  const folders = useWorkspaceStore((state) => state.folders);
  const windows = useWindowStore((state) => state.windows);
  const label = useWindowStore((state) => state.label);
  const [now] = useState(() => Math.floor(Date.now() / 1000));
  const repo = repos.find((entry) =>
    worktrees[entry.id]?.some((w) => w.path === worktree),
  );
  // Only what this window holds can be opened here.
  const own = (worktrees[repo?.id ?? ""] ?? []).filter(
    (entry) =>
      ownerOfWorktree(windows, { repos, folders, worktrees }, entry.path) ===
      label,
  );
  const rows = useSessions(own)
    .filter((row) => !finishedWorker(row))
    .sort((a, b) => b.updatedAt - a.updatedAt)
    .slice(0, 4);
  if (rows.length === 0) return null;

  return (
    <div className="mx-auto w-full max-w-4xl px-4 pt-8 animate-in fade-in duration-300 motion-reduce:animate-none">
      <h3 className="px-2.5 pb-1 text-ui text-muted-foreground">
        {copy.sessions.recent}
      </h3>
      <ul
        aria-label={copy.sessions.recent}
        className="grid grid-cols-1 gap-0.5"
      >
        {rows.map((row) => (
          <li key={row.id}>
            <button
              type="button"
              onClick={() => showSession(row)}
              className="flex h-7 w-full items-center gap-2.5 rounded-md px-2.5 text-left text-ui text-muted-foreground transition-colors outline-none hover:bg-muted hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring motion-reduce:transition-none"
            >
              {row.harness ? (
                <AgentBrandIcon
                  harness={row.harness}
                  className="size-3.5 shrink-0"
                />
              ) : (
                <TerminalWindowIcon aria-hidden className="size-3.5 shrink-0" />
              )}
              <span className="min-w-0 flex-1 truncate">{row.title}</span>
              <span className="shrink-0 text-meta opacity-70">
                {threadAge(row.updatedAt, now)}
              </span>
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}
