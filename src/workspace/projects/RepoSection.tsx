import { memo, useMemo, useRef, useState } from "react";
import { ImageIcon } from "@phosphor-icons/react";
import { DotsThreeIcon, PlusIcon } from "@/components/icons/line-icons";

import type { Repo, WorktreeInfo } from "@/bindings";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useHomeBotsStore } from "@/bots/home-bots-store";
import { useChatStore } from "@/chat/chat-store";
import { useWorkAreaStore } from "@/work-area/work-area-store";
import { useDialogStore } from "@/dialog-store";
import { useEditorStore } from "@/editor/editor-store";
import { cn } from "@/lib/utils";
import { useTerminalStore } from "@/terminal/terminal-store";
import { MachineBadge } from "@/remote/MachineBadge";
import { LinkedRemotePreparationRows } from "@/remote/RemoteProjectRows";
import { isSshWorktreeKey } from "@/remote/worktree-key";
import { SidebarEntityIcon } from "@/sidebar-icons/SidebarEntityIcon";
import { SidebarIconDialog } from "@/sidebar-icons/SidebarIconDialog";
import { copy } from "@/ui-copy";
import { sidebarIconCopy } from "@/ui-copy/sidebar-icons";
import { WindowOwnerBadge } from "@/windows/WindowOwnerBadge";
import { WindowMenu } from "@/windows/WindowMenu";
import { StateDot } from "@/workspace/worktrees/StateDot";
import {
  byOrder,
  useSidebarViewStore,
} from "@/workspace/projects/sidebar-view-store";
import { useReorder } from "@/workspace/projects/use-reorder";
import { CollapsedSummary } from "@/workspace/projects/CollapsedSummary";
import type { GroupSummary } from "@/workspace/projects/collapsed-summary";
import { SessionList } from "@/workspace/projects/SessionList";
import { WorktreesSubmenu } from "@/workspace/worktrees/WorktreesSubmenu";
import {
  useWorkspaceStore,
  type PendingWorktree,
} from "@/workspace/workspace-store";

interface RepoSectionProps {
  repo: Repo;
  summary: GroupSummary;
  worktrees: WorktreeInfo[];
  pending: PendingWorktree[];
  collapsed: boolean;
  selectedPath: string | null;
  onSelectWorktree: (path: string) => void;
  windowOwner?: string;
}

function RepoSectionView({
  repo,
  summary,
  worktrees,
  pending,
  collapsed,
  selectedPath,
  onSelectWorktree,
  windowOwner,
}: RepoSectionProps) {
  const toggleRepo = useWorkspaceStore((state) => state.toggleRepo);
  const refreshWorktrees = useWorkspaceStore((state) => state.refreshWorktrees);
  const askRemoveRepo = useDialogStore((state) => state.askRemoveRepo);
  const askMove = useDialogStore((state) => state.askMove);
  const sessions = useTerminalStore((state) => state.sessions);
  const reorder = useReorder("projects");
  const [editingIcon, setEditingIcon] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  // The session on screen is never hidden: its project cannot be folded meanwhile.
  const beside = useWorkAreaStore(
    (state) =>
      state.open &&
      selectedPath !== null &&
      state.active[selectedPath]?.startsWith("terminal:"),
  );
  const holdsSession = useChatStore(
    (state) =>
      selectedPath !== null &&
      worktrees.some((worktree) => worktree.path === selectedPath) &&
      (state.current[selectedPath] !== undefined || Boolean(beside)),
  );
  const folded = collapsed && !holdsSession;
  const allProjectIds = () =>
    byOrder(
      useWorkspaceStore.getState().repos.map((entry) => entry.id),
      useSidebarViewStore.getState().order.projects,
      (id) => id,
    );
  // Read on the key press: which project sits above or below is what the tree shows.
  const shownProjectIds = () =>
    Array.from(
      document.querySelectorAll<HTMLElement>("[data-project-id]"),
      (element) => element.dataset.projectId ?? "",
    );
  const main = worktrees.find((worktree) => worktree.isMain) ?? worktrees[0];
  const newSession = () => {
    if (!main) return;
    if (collapsed) toggleRepo(repo.id);
    onSelectWorktree(main.path);
    useHomeBotsStore.getState().leave();
    useEditorStore.getState().show(main.path, null);
    useChatStore.getState().fresh(main.path);
  };
  // Only a project that lives on a machine; a local one with remote worktrees stays local.
  const machine = isSshWorktreeKey(repo.path) ? main?.destination : undefined;
  const menuTrigger = useRef<HTMLButtonElement>(null);
  const openingIcon = useRef(false);

  const runningByPath = useMemo(() => {
    const counts = new Map<string, number>();
    for (const session of sessions) {
      if (session.running) {
        counts.set(
          session.worktreePath,
          (counts.get(session.worktreePath) ?? 0) + 1,
        );
      }
    }
    return counts;
  }, [sessions]);

  return (
    // Every repo sits one step in from the folder rows, inside a folder or not.
    <li className="not-first:mt-3">
      <div className="group/repo relative">
        <button
          type="button"
          data-nav-item
          onContextMenu={(event) => {
            event.preventDefault();
            setMenuOpen(true);
          }}
          aria-expanded={!folded}
          aria-label={
            folded ? copy.repo.expand(repo.name) : copy.repo.collapse(repo.name)
          }
          data-project-id={repo.id}
          {...reorder(repo.id, allProjectIds, shownProjectIds())}
          aria-describedby={
            cn(
              machine && `repo-machine-${repo.id}`,
              folded && `repo-summary-${repo.id}`,
            ) || undefined
          }
          aria-disabled={holdsSession || undefined}
          onClick={() => {
            if (!holdsSession) toggleRepo(repo.id);
          }}
          className="flex h-7 w-full items-center gap-1.5 rounded-md px-1.5 text-left text-ui font-medium text-sidebar-foreground group-hover/repo:bg-sidebar-accent/50 group-hover/repo:pr-14 group-has-[:focus-visible]/repo:pr-14"
        >
          <SidebarEntityIcon kind="project" id={repo.id} />
          <span
            className={cn(
              "min-w-0 flex-1 truncate",
              repo.missing && "text-muted-foreground",
            )}
            title={repo.missing ? copy.repo.missingHint(repo.path) : repo.path}
          >
            {repo.name}
          </span>
          {machine && (
            <MachineBadge
              id={`repo-machine-${repo.id}`}
              hostId={machine.hostId}
              label={machine.label}
            />
          )}
          <WindowOwnerBadge owner={windowOwner} />
          {repo.missing && (
            <span className="shrink-0 text-meta font-normal text-muted-foreground">
              {copy.repo.missing}
            </span>
          )}
          {folded && (
            <CollapsedSummary
              id={`repo-summary-${repo.id}`}
              kind="sessions"
              summary={summary}
            />
          )}
        </button>
        <div className="pointer-events-none absolute top-0.5 right-1 flex items-center gap-0.5 opacity-0 transition-opacity group-has-[:focus-visible]/repo:opacity-100 group-hover/repo:opacity-100 has-[[data-state=open]]:opacity-100">
          <TooltipIconButton
            size="icon-xs"
            className="pointer-events-auto"
            label={copy.sessions.new}
            onClick={newSession}
          >
            <PlusIcon />
          </TooltipIconButton>
          <DropdownMenu open={menuOpen} onOpenChange={setMenuOpen}>
            <DropdownMenuTrigger asChild>
              <TooltipIconButton
                label={copy.repo.actions(repo.name)}
                ref={menuTrigger}
                size="icon-xs"
                className="pointer-events-auto"
              >
                <DotsThreeIcon />
              </TooltipIconButton>
            </DropdownMenuTrigger>
            <DropdownMenuContent
              align="end"
              className="min-w-44"
              onCloseAutoFocus={(event) => {
                if (!openingIcon.current) return;
                event.preventDefault();
                openingIcon.current = false;
              }}
            >
              <WorktreesSubmenu
                repoId={repo.id}
                worktrees={worktrees}
                runningByPath={runningByPath}
              />
              <DropdownMenuItem
                onSelect={() => {
                  openingIcon.current = true;
                  setEditingIcon(true);
                }}
              >
                <ImageIcon aria-hidden />
                {sidebarIconCopy.change}
              </DropdownMenuItem>
              <DropdownMenuItem
                onSelect={() => askMove({ kind: "repo", repo })}
              >
                {copy.repo.moveToFolder}
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={() => void refreshWorktrees(repo.id)}>
                {copy.repo.refresh}
              </DropdownMenuItem>
              <WindowMenu
                claim={{ kind: "project", id: repo.id }}
                variant="dropdown"
              />
              <DropdownMenuSeparator />
              <DropdownMenuItem
                variant="destructive"
                onSelect={() => askRemoveRepo(repo)}
              >
                {copy.repo.removeFromList}
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </div>

      {editingIcon && (
        <SidebarIconDialog
          kind="project"
          id={repo.id}
          name={repo.name}
          onClose={() => setEditingIcon(false)}
          onRestoreFocus={() => menuTrigger.current?.focus()}
        />
      )}
      {!folded && <SessionList worktrees={worktrees} />}
      {!folded && (
        <ul className="grid grid-cols-1 gap-1">
          <LinkedRemotePreparationRows repoId={repo.id} />
          {pending.map((item) => (
            <li
              key={item.id}
              className="flex h-7 items-center gap-2 pr-2 pl-7 text-ui text-muted-foreground"
            >
              <StateDot state="creating" />
              <span className="truncate">
                {copy.worktree.creating(item.name)}
              </span>
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}

/** Redraws only the repo whose own data changed; the panel hands every repo fresh `pending` and `summary` objects. */
export const RepoSection = memo(RepoSectionView, (before, after) => {
  const same = <T,>(a: T[], b: T[]) =>
    a.length === b.length && a.every((item, index) => item === b[index]);
  return (
    before.repo === after.repo &&
    before.worktrees === after.worktrees &&
    before.collapsed === after.collapsed &&
    before.selectedPath === after.selectedPath &&
    before.onSelectWorktree === after.onSelectWorktree &&
    before.windowOwner === after.windowOwner &&
    same(before.pending, after.pending) &&
    before.summary.projects === after.summary.projects &&
    before.summary.worktrees === after.summary.worktrees &&
    before.summary.runningAgents === after.summary.runningAgents &&
    before.summary.needingYou === after.summary.needingYou
  );
});
