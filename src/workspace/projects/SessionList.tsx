import { useState, type ReactNode } from "react";
import {
  CheckIcon,
  QuestionIcon,
  RobotIcon,
  StopIcon,
  TerminalWindowIcon,
  XIcon,
} from "@phosphor-icons/react";

import { WorktreeMachine } from "@/remote/MachineBadge";
import { DotsThreeIcon } from "@/components/icons/line-icons";
import type { WorktreeInfo } from "@/bindings";
import { useHomeBotsStore } from "@/bots/home-bots-store";
import { useChatStore } from "@/chat/chat-store";
import { useWorkAreaStore } from "@/work-area/work-area-store";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { useEditorStore } from "@/editor/editor-store";
import { cn } from "@/lib/utils";
import { requestCloseTerminal } from "@/terminal/terminal-actions";
import { useTerminalStore } from "@/terminal/terminal-store";
import { copy } from "@/ui-copy";
import { useProjectFilterStore } from "@/workspace/projects/project-filter-store";
import {
  byOrder,
  useSidebarViewStore,
} from "@/workspace/projects/sidebar-view-store";
import { useReorder } from "@/workspace/projects/use-reorder";
import { useSessions } from "@/workspace/projects/use-project-sessions";
import { useWorkspaceStore } from "@/workspace/workspace-store";

import { listedSessions, type ProjectSession } from "./project-sessions";

/** One project's active and opened sessions. */
export function SessionList({ worktrees }: { worktrees: WorktreeInfo[] }) {
  return <SessionRows rows={useSessions(worktrees)} nested />;
}

export function SessionRows({
  rows: all_,
  nested = false,
}: {
  rows: (ProjectSession & { project?: string })[];
  /** Under its project, along a guide line from the project's icon. */
  nested?: boolean;
}) {
  const current = useChatStore((state) => state.current);
  // The terminal tab on screen beside the conversation, in each worktree.
  const tabs = useWorkAreaStore((state) => state.active);
  const beside = useWorkAreaStore((state) => state.open);
  const selected = useWorkspaceStore((state) => state.selectedWorktreePath);
  const opened = useChatStore((state) => state.opened);
  const [deleting, setDeleting] = useState<ProjectSession | null>(null);

  const sort = useSidebarViewStore((state) => state.sort);
  const order = useSidebarViewStore((state) => state.order.sessions);
  const activeOnly =
    useProjectFilterStore((state) => state.filter) === "active";
  const reorder = useReorder("sessions");
  const sorted =
    sort === "recent"
      ? [...all_].sort((a, b) => b.startedAt - a.startedAt)
      : byOrder(all_, order, (row) => row.id);
  const homeBot = useHomeBotsStore((state) => state.open);
  const onScreen = (row: ProjectSession) =>
    !homeBot &&
    row.worktree === selected &&
    (row.kind === "terminal"
      ? beside && tabs[row.worktree] === `terminal:${row.id}`
      : current[row.worktree] === row.id);

  // The one on screen stays listed whatever hides the others.
  const shown = listedSessions(
    sorted.filter((row) => !activeOnly || row.active || onScreen(row)),
    onScreen,
    opened,
  );
  const shownIds = shown.map((row) => row.id);
  // Every session in the order it has now, listed here or not.
  const allIds = () => {
    const { chats } = useChatStore.getState();
    const { sessions } = useTerminalStore.getState();
    const known = [...chats, ...sessions]
      .sort((a, b) => a.startedAt - b.startedAt)
      .map((entry) => entry.id);
    return byOrder(known, order, (id) => id);
  };
  // A project with nothing to show is only its name.
  if (shown.length === 0) return null;
  return (
    <ul
      className={cn(
        "grid grid-cols-1 gap-1",
        nested &&
          "relative pt-0.5 pl-5 before:absolute before:inset-y-1 before:left-3.5 before:w-px before:bg-sidebar-border",
      )}
    >
      {shown.map((row) => (
        <SessionContextMenu
          key={row.id}
          row={row}
          onDelete={() => setDeleting(row)}
        >
          <li
            {...reorder(row.id, allIds, shownIds)}
            className={cn(
              "group/session flex items-center rounded-md",
              onScreen(row) ? "bg-card" : "hover:bg-card/50",
            )}
          >
            <button
              type="button"
              data-nav-item
              aria-current={onScreen(row) ? "true" : undefined}
              onClick={() => showSession(row)}
              className={cn(
                "flex h-7 min-w-0 flex-1 items-center gap-2 rounded-md pr-2 text-left text-nested outline-none focus-visible:ring-2 focus-visible:ring-ring",
                nested ? "pl-2" : "pl-4",
              )}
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
              {row.by && (
                <span className="flex max-w-24 shrink-0 items-center gap-1 text-meta text-muted-foreground">
                  <RobotIcon aria-hidden className="size-3 shrink-0" />
                  <span className="truncate">
                    <span className="sr-only">{copy.sessions.askedBy} </span>
                    {row.by}
                  </span>
                </span>
              )}
              {(row.project ?? row.branch) && (
                <span className="max-w-28 shrink-0 truncate text-meta text-muted-foreground">
                  {row.project
                    ? [row.project, row.branch].filter(Boolean).join(" / ")
                    : row.branch}
                </span>
              )}
              {row.project && <WorktreeMachine path={row.worktree} />}
              {row.status && <SessionStatus status={row.status} />}
            </button>
            {row.kind === "worker" ? (
              row.active && (
                <TooltipIconButton
                  size="icon-xs"
                  label={copy.chat.workers.stop(row.title)}
                  className="mr-0.5 hidden group-focus-within/session:inline-flex group-hover/session:inline-flex"
                  onClick={() => useChatStore.getState().stopWorker(row.id)}
                >
                  <StopIcon />
                </TooltipIconButton>
              )
            ) : (
              <>
                {row.kind === "chat" && (
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <TooltipIconButton
                        size="icon-xs"
                        label={copy.sessions.more(row.title)}
                        className="hidden group-focus-within/session:inline-flex group-hover/session:inline-flex data-[state=open]:inline-flex"
                      >
                        <DotsThreeIcon />
                      </TooltipIconButton>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="end" className="min-w-44">
                      <DropdownMenuItem
                        onSelect={() => useChatStore.getState().archive(row.id)}
                      >
                        {copy.sessions.archiveAction}
                      </DropdownMenuItem>
                      <DropdownMenuItem
                        variant="destructive"
                        onSelect={() => setDeleting(row)}
                      >
                        {copy.sessions.deleteAction}
                      </DropdownMenuItem>
                    </DropdownMenuContent>
                  </DropdownMenu>
                )}
                {/* A conversation that works or waits cannot be taken off the list. */}
                {(row.kind === "terminal" ||
                  (row.status !== "working" && row.status !== "needsYou")) && (
                  <TooltipIconButton
                    size="icon-xs"
                    label={copy.sessions.close(row.title)}
                    className="mr-0.5 hidden group-focus-within/session:inline-flex group-hover/session:inline-flex"
                    onClick={() => {
                      if (row.kind === "chat")
                        useChatStore.getState().dismiss(row.id);
                      else requestCloseTerminal(row.id);
                    }}
                  >
                    <XIcon />
                  </TooltipIconButton>
                )}
              </>
            )}
          </li>
        </SessionContextMenu>
      ))}
      {deleting && (
        <DeleteSessionDialog
          session={deleting}
          onClose={() => setDeleting(null)}
        />
      )}
    </ul>
  );
}

/** Puts a session on screen: its worktree, then the conversation or the terminal tab. */
export function showSession(
  row: Pick<ProjectSession, "kind" | "id" | "worktree">,
) {
  useHomeBotsStore.getState().leave();
  useWorkspaceStore.getState().selectWorktree(row.worktree);
  useEditorStore.getState().show(row.worktree, null);
  if (row.kind === "terminal")
    useTerminalStore.getState().setActive(row.worktree, row.id);
  else useChatStore.getState().open(row);
}

/** Right click on a conversation: what its row's menu has. Other rows have none. */
export function SessionContextMenu({
  row,
  onDelete,
  children,
}: {
  row: ProjectSession;
  onDelete: () => void;
  children: ReactNode;
}) {
  return (
    <ContextMenu>
      <ContextMenuTrigger asChild disabled={row.kind !== "chat"}>
        {children}
      </ContextMenuTrigger>
      <ContextMenuContent className="min-w-44">
        <ContextMenuItem
          onSelect={() => useChatStore.getState().archive(row.id)}
        >
          {copy.sessions.archiveAction}
        </ContextMenuItem>
        <ContextMenuItem variant="destructive" onSelect={onDelete}>
          {copy.sessions.deleteAction}
        </ContextMenuItem>
      </ContextMenuContent>
    </ContextMenu>
  );
}

/** A saved conversation does not come back, so deleting it is confirmed. */
export function DeleteSessionDialog({
  session,
  onClose,
}: {
  session: ProjectSession;
  onClose: () => void;
}) {
  return (
    <AlertDialog open onOpenChange={(open) => !open && onClose()}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{copy.sessions.deleteTitle}</AlertDialogTitle>
          <AlertDialogDescription>
            {copy.sessions.deleteBody(session.title)}
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>{copy.sessions.deleteKeep}</AlertDialogCancel>
          <AlertDialogAction
            variant="destructive"
            onClick={() => useChatStore.getState().close(session.id)}
          >
            {copy.sessions.deleteConfirm}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

/** A shape for each state, so it never rests on colour alone. */
export function SessionStatus({
  status,
}: {
  status: NonNullable<ProjectSession["status"]>;
}) {
  return (
    <span title={copy.sessions.status[status]} className="shrink-0">
      {status === "working" && (
        <span className="block size-1.5 rounded-full bg-live" />
      )}
      {status === "needsYou" && (
        <QuestionIcon aria-hidden className="size-3 text-attention" />
      )}
      {status === "done" && (
        <CheckIcon aria-hidden className="size-3 text-muted-foreground" />
      )}
      <span className="sr-only">{copy.sessions.status[status]}</span>
    </span>
  );
}
