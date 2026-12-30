import { useState } from "react";
import {
  CheckIcon,
  QuestionIcon,
  TerminalWindowIcon,
  XIcon,
} from "@phosphor-icons/react";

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

import type { ProjectSession } from "./project-sessions";

/** Older sessions wait behind "Show all". */
const SHOWN = 5;

/** One project's sessions, the older ones behind "Show all". */
export function SessionList({ worktrees }: { worktrees: WorktreeInfo[] }) {
  return <SessionRows rows={useSessions(worktrees)} limit={SHOWN} nested />;
}

export function SessionRows({
  rows: all_,
  limit = Infinity,
  nested = false,
}: {
  rows: (ProjectSession & { project?: string })[];
  limit?: number;
  /** Under its project, along a guide line from the project's icon. */
  nested?: boolean;
}) {
  const current = useChatStore((state) => state.current);
  // The terminal tab on screen beside the conversation, in each worktree.
  const tabs = useWorkAreaStore((state) => state.active);
  const beside = useWorkAreaStore((state) => state.open);
  const selected = useWorkspaceStore((state) => state.selectedWorktreePath);
  const [all, setAll] = useState(false);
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
    (row.kind === "chat"
      ? current[row.worktree] === row.id
      : beside && tabs[row.worktree] === `terminal:${row.id}`);

  // The one on screen stays listed whatever hides the others.
  const rows = sorted.filter(
    (row) => !activeOnly || row.active || onScreen(row),
  );
  const hidden = all ? 0 : Math.max(0, rows.length - limit);
  const shown = rows.filter(
    (row, index) =>
      // The newest are at the top when sorted by it, at the bottom otherwise.
      (sort === "recent" ? index < rows.length - hidden : index >= hidden) ||
      onScreen(row),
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
  return (
    <ul
      className={cn(
        "grid grid-cols-1 gap-1",
        nested &&
          "relative pt-0.5 pl-5 before:absolute before:inset-y-1 before:left-3.5 before:w-px before:bg-sidebar-border",
      )}
    >
      {hidden > 0 && (
        <li>
          <button
            type="button"
            className="flex h-7 w-full items-center rounded-md pl-2 text-meta text-muted-foreground hover:bg-sidebar-accent/50"
            onClick={() => setAll(true)}
          >
            {copy.sessions.showAll(rows.length)}
          </button>
        </li>
      )}
      {shown.map((row) => (
        <li
          key={row.id}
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
            {(row.project ?? row.branch) && (
              <span className="max-w-28 shrink-0 truncate text-meta text-muted-foreground">
                {row.project
                  ? [row.project, row.branch].filter(Boolean).join(" / ")
                  : row.branch}
              </span>
            )}
            {row.status && <SessionStatus status={row.status} />}
          </button>
          <TooltipIconButton
            size="icon-xs"
            label={
              row.kind === "chat"
                ? copy.sessions.delete(row.title)
                : copy.sessions.close(row.title)
            }
            className="mr-0.5 hidden group-focus-within/session:inline-flex group-hover/session:inline-flex"
            onClick={() => {
              // A saved conversation does not come back, so it is asked for first.
              if (row.kind === "chat") setDeleting(row);
              else requestCloseTerminal(row.id);
            }}
          >
            <XIcon />
          </TooltipIconButton>
        </li>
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
