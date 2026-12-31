import { useEffect, useState } from "react";
import {
  ArrowLeftIcon,
  GitBranchIcon,
  PlusIcon,
  TerminalWindowIcon,
  XIcon,
} from "@phosphor-icons/react";

import type { WorktreeInfo } from "@/bindings";
import { useChatStore } from "@/chat/chat-store";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useDialogStore } from "@/dialog-store";
import { useEditorStore } from "@/editor/editor-store";
import { cn } from "@/lib/utils";
import { TerminalWorkspace } from "@/terminal/TerminalWorkspace";
import { requestCloseTerminal } from "@/terminal/terminal-actions";
import { copy } from "@/ui-copy";
import { windowScopeCopy } from "@/ui-copy/window-scope";
import { useWorkAreaStore } from "@/work-area/work-area-store";
import {
  claimedScope,
  paneProjects,
  type PaneContext,
  type PaneProject,
  type WorkWindowPane,
} from "@/windows/work-window-content";
import {
  listedSessions,
  type ProjectSession,
} from "@/workspace/projects/project-sessions";
import {
  DeleteSessionDialog,
  SessionContextMenu,
  SessionRows,
  SessionStatus,
  showSession,
} from "@/workspace/projects/SessionList";
import { useSessions } from "@/workspace/projects/use-project-sessions";
import { useWorkspaceStore } from "@/workspace/workspace-store";

// The worktree each pane had on screen, so coming back to its tab lands there.
const lastShown = new Map<string, string>();

interface ScopedPaneProps {
  pane: WorkWindowPane;
  context: PaneContext;
  focused: boolean;
  onFocus: (focused: boolean) => void;
}

/** A workspace, project or worktree in a window of its own. */
export function ScopedPane({
  pane,
  context,
  focused,
  onFocus,
}: ScopedPaneProps) {
  const projects = paneProjects(pane, context);
  const paths = projects.flatMap(({ worktrees }) =>
    worktrees.map((worktree) => worktree.path),
  );
  const selected = useWorkspaceStore((state) => state.selectedWorktreePath);
  const inPane = selected !== null && paths.includes(selected);
  const fallback =
    paths.find((path) => path === lastShown.get(pane.key)) ?? paths[0];

  useEffect(() => {
    if (inPane) lastShown.set(pane.key, selected);
    else if (fallback) useWorkspaceStore.getState().selectWorktree(fallback);
  }, [inPane, selected, fallback, pane.key]);

  if (pane.kind === "workspace" && !focused)
    return <Board pane={pane} projects={projects} onOpen={onFocus} />;
  if (!inPane) return <Empty />;

  return (
    <>
      {pane.kind === "project" && <Worktrees projects={projects} />}
      <TerminalWorkspace
        onToggleSidebar={() => undefined}
        context={
          pane.kind === "workspace" ? (
            <Button variant="ghost" onClick={() => onFocus(false)}>
              <ArrowLeftIcon />
              {windowScopeCopy.board}
            </Button>
          ) : pane.kind === "worktree" ? (
            <SessionTabs worktrees={projects[0].worktrees} />
          ) : (
            <></>
          )
        }
      />
    </>
  );
}

function Empty() {
  return (
    <p className="m-auto text-meta text-muted-foreground">
      {windowScopeCopy.noProjects}
    </p>
  );
}

function newSession(path: string) {
  useWorkspaceStore.getState().selectWorktree(path);
  useEditorStore.getState().show(path, null);
  useChatStore.getState().fresh(path);
}

/** A project's navigation: its worktrees, each with its own sessions. */
function Worktrees({ projects }: { projects: PaneProject[] }) {
  return (
    <aside className="surface-block flex w-60 shrink-0 flex-col gap-3 overflow-y-auto bg-sidebar p-2 text-sidebar-foreground max-[760px]:hidden">
      {projects.map(({ repo, worktrees }) => (
        <div key={repo.id} className="flex flex-col gap-3">
          {worktrees.map((worktree) => (
            <Worktree key={worktree.path} worktree={worktree} />
          ))}
          <Button
            variant="ghost"
            className="justify-start text-muted-foreground"
            onClick={() =>
              useWorkspaceStore.getState().openNewWorktree(repo.id)
            }
          >
            <PlusIcon />
            {copy.repo.newWorktree}
          </Button>
        </div>
      ))}
    </aside>
  );
}

function Worktree({ worktree }: { worktree: WorktreeInfo }) {
  const selected = useWorkspaceStore(
    (state) => state.selectedWorktreePath === worktree.path,
  );
  // shortcut: a bot's workers are listed in the main window only.
  const rows = useSessions([worktree])
    .filter((row) => row.kind !== "worker")
    .map((row) => ({ ...row, branch: null }));
  const name = worktree.branch ?? worktree.name;
  return (
    <section aria-label={name}>
      <div className="flex items-center gap-1">
        <button
          type="button"
          aria-current={selected ? "true" : undefined}
          onClick={() =>
            useWorkspaceStore.getState().selectWorktree(worktree.path)
          }
          className={cn(
            "flex h-7 min-w-0 flex-1 items-center gap-2 rounded-md px-2 text-left text-ui font-medium outline-none focus-visible:ring-2 focus-visible:ring-ring",
            selected ? "bg-muted" : "hover:bg-muted/60",
          )}
        >
          <GitBranchIcon aria-hidden className="size-3.5 shrink-0" />
          <span className="truncate">{name}</span>
        </button>
        <TooltipIconButton
          label={copy.sessions.new}
          onClick={() => newSession(worktree.path)}
        >
          <PlusIcon />
        </TooltipIconButton>
      </div>
      <SessionRows rows={rows} />
    </section>
  );
}

/** A worktree's sessions as tabs in the top strip. */
function SessionTabs({ worktrees }: { worktrees: WorktreeInfo[] }) {
  const sessions = useSessions(worktrees);
  const current = useChatStore((state) => state.current);
  // Terminals already have tabs in the work area, while it is open.
  const areaOpen = useWorkAreaStore((state) => state.open);
  const [deleting, setDeleting] = useState<ProjectSession | null>(null);
  const opened = useChatStore((state) => state.opened);
  const rows = listedSessions(
    sessions.filter(
      (row) => row.kind === "chat" || (row.kind === "terminal" && !areaOpen),
    ),
    (row) => current[row.worktree] === row.id,
    opened,
  );
  const path = worktrees[0]?.path;

  return (
    <div className="flex min-w-0 items-center gap-1 overflow-x-auto">
      {rows.map((row) => {
        const shown = row.kind === "chat" && current[row.worktree] === row.id;
        return (
          <SessionContextMenu
            key={row.id}
            row={row}
            onDelete={() => setDeleting(row)}
          >
            <div
              className={cn(
                "flex h-7 shrink-0 items-center rounded-md",
                shown ? "bg-muted" : "hover:bg-muted/60",
              )}
            >
              <button
                type="button"
                aria-current={shown ? "true" : undefined}
                onClick={() => showSession(row)}
                className="flex h-7 max-w-48 items-center gap-1.5 rounded-md px-2 text-ui outline-none focus-visible:ring-2 focus-visible:ring-ring"
              >
                <SessionIcon row={row} />
                <span className="truncate">{row.title}</span>
                {row.status && <SessionStatus status={row.status} />}
              </button>
              {shown &&
                row.status !== "working" &&
                row.status !== "needsYou" && (
                  <TooltipIconButton
                    size="icon-xs"
                    className="mr-0.5"
                    label={copy.sessions.close(row.title)}
                    onClick={() => useChatStore.getState().dismiss(row.id)}
                  >
                    <XIcon />
                  </TooltipIconButton>
                )}
              {row.kind === "terminal" && (
                <TooltipIconButton
                  size="icon-xs"
                  className="mr-0.5"
                  label={copy.sessions.close(row.title)}
                  onClick={() => requestCloseTerminal(row.id)}
                >
                  <XIcon />
                </TooltipIconButton>
              )}
            </div>
          </SessionContextMenu>
        );
      })}
      {path && (
        <TooltipIconButton
          size="icon"
          label={copy.sessions.new}
          onClick={() => newSession(path)}
        >
          <PlusIcon />
        </TooltipIconButton>
      )}
      {deleting && (
        <DeleteSessionDialog
          session={deleting}
          onClose={() => setDeleting(null)}
        />
      )}
    </div>
  );
}

function SessionIcon({ row }: { row: ProjectSession }) {
  return row.harness ? (
    <AgentBrandIcon harness={row.harness} className="size-3.5 shrink-0" />
  ) : (
    <TerminalWindowIcon aria-hidden className="size-3.5 shrink-0" />
  );
}

const COLUMNS = [
  { title: copy.inbox.needsYou, holds: ["needsYou"] },
  { title: windowScopeCopy.working, holds: ["working"] },
  { title: windowScopeCopy.idle, holds: ["done", null] },
] as const;

/** A workspace at a glance: every session of its projects, by what it is waiting for. */
function Board({
  pane,
  projects,
  onOpen,
}: {
  pane: WorkWindowPane;
  projects: PaneProject[];
  onOpen: (focused: boolean) => void;
}) {
  const sessions = useSessions(
    projects.flatMap((entry) => entry.worktrees),
  ).filter((row) => row.kind !== "worker");
  const places = new Map(
    projects.flatMap(({ repo, worktrees }) =>
      worktrees.map((worktree) => [
        worktree.path,
        `${repo.name} / ${worktree.branch ?? worktree.name}`,
      ]),
    ),
  );

  return (
    <main className="surface-block flex min-w-0 flex-1 flex-col gap-3 bg-background p-3">
      <div className="flex justify-end">
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button>
              <PlusIcon />
              {copy.sessions.new}
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" className="min-w-56">
            {[...places].map(([path, place]) => (
              <DropdownMenuItem
                key={path}
                onSelect={() => {
                  newSession(path);
                  onOpen(true);
                }}
              >
                {place}
              </DropdownMenuItem>
            ))}
            {places.size > 0 && <DropdownMenuSeparator />}
            <DropdownMenuItem
              onSelect={() => {
                // A new project goes to the workspace on screen.
                useWorkspaceStore
                  .getState()
                  .switchWorkspace(claimedScope(pane.id));
                useDialogStore.getState().askAddProject(true);
              }}
            >
              {copy.sidebar.addProject}
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
      <div className="grid min-h-0 flex-1 grid-cols-3 gap-3 max-[760px]:grid-cols-1 max-[760px]:overflow-y-auto">
        {COLUMNS.map(({ title, holds }) => {
          const rows = sessions
            .filter((row) =>
              (holds as readonly ProjectSession["status"][]).includes(
                row.status,
              ),
            )
            .reverse();
          return (
            <section
              key={title}
              aria-label={title}
              className="flex min-h-0 flex-col gap-2"
            >
              <h2 className="text-meta font-medium text-muted-foreground">
                {title} · {rows.length}
              </h2>
              <ul className="flex min-h-0 flex-col gap-1.5 overflow-y-auto">
                {rows.length === 0 && (
                  <li className="rounded-lg border border-dashed border-hairline p-3 text-meta text-muted-foreground">
                    {windowScopeCopy.emptyColumn}
                  </li>
                )}
                {rows.map((row) => (
                  <li key={row.id}>
                    <button
                      type="button"
                      onClick={() => {
                        showSession(row);
                        onOpen(true);
                      }}
                      className="flex w-full flex-col gap-1 rounded-lg bg-muted/40 p-3 text-left outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring"
                    >
                      <span className="flex items-center gap-2">
                        <SessionIcon row={row} />
                        <span className="min-w-0 flex-1 truncate text-ui">
                          {row.title}
                        </span>
                        {row.status && <SessionStatus status={row.status} />}
                      </span>
                      <span className="truncate text-meta text-muted-foreground">
                        {places.get(row.worktree)}
                      </span>
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          );
        })}
      </div>
    </main>
  );
}
