import { useState } from "react";
import {
  MagnifyingGlassIcon,
  NotePencilIcon,
  TerminalWindowIcon,
} from "@phosphor-icons/react";

import { useHomeBotsStore } from "@/bots/home-bots-store";
import { threadAge } from "@/bots/thread-age";
import { useChatStore } from "@/chat/chat-store";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
} from "@/components/ui/command";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { useEditorStore } from "@/editor/editor-store";
import { revealInProject } from "@/inbox/reveal-worktree";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { useTerminalStore } from "@/terminal/terminal-store";
import { copy } from "@/ui-copy";
import { useWorkspaceStore } from "@/workspace/workspace-store";

import { projectSessions } from "./project-sessions";

export const HOME_ROW =
  "flex h-7 w-full items-center gap-2 rounded-md px-1.5 text-left text-ui outline-none hover:bg-sidebar-accent/50 focus-visible:ring-2 focus-visible:ring-ring";

/** An empty composer on the worktree in hand, or the first project's own. */
export function NewSessionAction({ onNavigate }: { onNavigate?: () => void }) {
  const start = () => {
    const { selectedWorktreePath, repos, worktrees } =
      useWorkspaceStore.getState();
    const path =
      selectedWorktreePath ??
      repos.flatMap((repo) => worktrees[repo.id] ?? [])[0]?.path;
    if (!path) return;
    useHomeBotsStore.getState().leave();
    useEditorStore.getState().show(path, null);
    useRightPanelStore.getState().expandSection(null);
    useWorkspaceStore.getState().selectWorktree(path);
    useChatStore.getState().fresh(path);
    onNavigate?.();
  };
  return (
    <button type="button" onClick={start} className={HOME_ROW}>
      <NotePencilIcon aria-hidden className="size-4 shrink-0" />
      {copy.sessions.new}
    </button>
  );
}

/** Every session of every project, newest first, by title, project or branch. */
export function SearchSessionsAction({
  onNavigate,
}: {
  onNavigate?: () => void;
}) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)} className={HOME_ROW}>
        <MagnifyingGlassIcon aria-hidden className="size-4 shrink-0" />
        {copy.sessions.search}
      </button>
      {open && (
        <Dialog open onOpenChange={setOpen}>
          <DialogContent
            // Esc and a click outside close it; a button would sit on the field.
            showCloseButton={false}
            className="overflow-hidden p-0 sm:max-w-2xl"
          >
            <DialogTitle className="sr-only">
              {copy.sessions.search}
            </DialogTitle>
            <DialogDescription className="sr-only">
              {copy.sessions.searchHint}
            </DialogDescription>
            <Results
              onPick={() => {
                setOpen(false);
                onNavigate?.();
              }}
            />
          </DialogContent>
        </Dialog>
      )}
    </>
  );
}

function Results({ onPick }: { onPick: () => void }) {
  const repos = useWorkspaceStore((state) => state.repos);
  const worktrees = useWorkspaceStore((state) => state.worktrees);
  const chats = useChatStore((state) => state.chats);
  const transcripts = useChatStore((state) => state.transcripts);
  const agents = useChatStore((state) => state.agents);
  const terminals = useTerminalStore((state) => state.sessions);
  // Read once on opening: ages do not need to tick under the cursor.
  const [now] = useState(() => Math.floor(Date.now() / 1000));
  const rows = repos
    .flatMap((repo) =>
      projectSessions(
        worktrees[repo.id] ?? [],
        chats,
        transcripts,
        agents,
        terminals,
      ).map((row) => ({ ...row, project: repo.name })),
    )
    .sort((a, b) => b.startedAt - a.startedAt);

  return (
    <Command className="p-1">
      <CommandInput placeholder={copy.sessions.search} />
      <CommandList className="max-h-[60vh] px-1">
        <CommandEmpty>{copy.sessions.noResults}</CommandEmpty>
        <CommandGroup heading={copy.sessions.recent}>
          {rows.map((row) => (
            <CommandItem
              key={row.id}
              value={row.id}
              keywords={[row.title, row.project, row.branch ?? ""]}
              onSelect={() => {
                revealInProject(row.worktree, {
                  [row.kind === "chat" ? "chatId" : "sessionId"]: row.id,
                });
                onPick();
              }}
            >
              {row.harness ? (
                <AgentBrandIcon harness={row.harness} className="size-4" />
              ) : (
                <TerminalWindowIcon aria-hidden />
              )}
              <span className="truncate">{row.title}</span>
              <span className="min-w-0 flex-1 truncate text-muted-foreground">
                {[row.project, row.branch].filter(Boolean).join(" / ")}
              </span>
              <span className="shrink-0 text-meta text-muted-foreground">
                {threadAge(row.startedAt, now)}
              </span>
            </CommandItem>
          ))}
        </CommandGroup>
      </CommandList>
    </Command>
  );
}
