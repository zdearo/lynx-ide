import { memo, useMemo, useRef, useState } from "react";
import { ImageIcon } from "@phosphor-icons/react";
import {
  CaretRightIcon,
  DotsThreeIcon,
  PlusIcon,
} from "@/components/icons/line-icons";

import type { Repo, WorktreeInfo } from "@/bindings";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useDialogStore } from "@/dialog-store";
import { cn } from "@/lib/utils";
import { shortcutLabel } from "@/platform-shortcuts";
import { tabTitles } from "@/terminal/terminal-tab-title";
import { useTerminalStore } from "@/terminal/terminal-store";
import type { AgentItem } from "@/agents/AgentGroup";
import { LinkedRemotePreparationRows } from "@/remote/RemoteProjectRows";
import { SidebarEntityIcon } from "@/sidebar-icons/SidebarEntityIcon";
import { SidebarIconDialog } from "@/sidebar-icons/SidebarIconDialog";
import { copy } from "@/ui-copy";
import { sidebarIconCopy } from "@/ui-copy/sidebar-icons";
import { WindowOwnerBadge } from "@/windows/WindowOwnerBadge";
import { WindowMenu } from "@/windows/WindowMenu";
import { StateDot } from "@/workspace/worktrees/StateDot";
import { CollapsedSummary } from "@/workspace/projects/CollapsedSummary";
import type { GroupSummary } from "@/workspace/projects/collapsed-summary";
import { WorktreeGroup } from "@/workspace/worktrees/WorktreeGroup";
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
  searching: boolean;
  selectedPath: string | null;
  onSelectWorktree: (path: string) => void;
  windowOwner?: string;
  worktreeOwners?: Record<string, string>;
}

function RepoSectionView({
  repo,
  summary,
  worktrees,
  pending,
  collapsed,
  searching,
  selectedPath,
  onSelectWorktree,
  windowOwner,
  worktreeOwners,
}: RepoSectionProps) {
  const toggleRepo = useWorkspaceStore((state) => state.toggleRepo);
  const openNewWorktree = useWorkspaceStore((state) => state.openNewWorktree);
  const refreshWorktrees = useWorkspaceStore((state) => state.refreshWorktrees);
  const askRemoveRepo = useDialogStore((state) => state.askRemoveRepo);
  const askMove = useDialogStore((state) => state.askMove);
  const sessions = useTerminalStore((state) => state.sessions);
  const [editingIcon, setEditingIcon] = useState(false);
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

  // Agents are the sessions started from a known agent; plain shells stay in the tab bar.
  const agentsByPath = useMemo(() => {
    const grouped = new Map<string, AgentItem[]>();
    const byPath = new Map<string, typeof sessions>();
    for (const session of sessions) {
      byPath.set(session.worktreePath, [
        ...(byPath.get(session.worktreePath) ?? []),
        session,
      ]);
    }
    for (const [path, own] of byPath) {
      // Titles are numbered across all of the worktree's tabs, so they match the tab bar.
      const titles = tabTitles(own);
      grouped.set(
        path,
        own.flatMap((session) =>
          session.harness === null
            ? []
            : [
                {
                  id: session.id,
                  harness: session.harness,
                  title: titles.get(session.id) ?? session.shell,
                  running: session.running,
                  exitCode: session.exitCode,
                  startedAt: session.startedAt,
                  status: session.agentStatus,
                },
              ],
        ),
      );
    }
    return grouped;
  }, [sessions]);

  return (
    // Every repo sits one step in from the folder rows, inside a folder or not.
    <li>
      <div className="group/repo relative">
        <ContextMenu>
          <ContextMenuTrigger asChild>
            <button
              type="button"
              data-nav-item
              aria-expanded={!collapsed}
              aria-label={
                collapsed
                  ? copy.repo.expand(repo.name)
                  : copy.repo.collapse(repo.name)
              }
              data-project-id={repo.id}
              aria-describedby={
                collapsed ? `repo-summary-${repo.id}` : undefined
              }
              aria-disabled={searching || undefined}
              onClick={() => {
                if (!searching) toggleRepo(repo.id);
              }}
              className={cn(
                "flex h-7 w-full items-center gap-1.5 rounded-md px-1.5 text-left text-ui font-medium text-sidebar-foreground hover:bg-sidebar-accent/50",
              )}
            >
              <SidebarEntityIcon kind="project" id={repo.id} />
              <span
                className={cn(
                  "min-w-0 flex-1 truncate",
                  repo.missing && "text-muted-foreground",
                )}
                title={
                  repo.missing ? copy.repo.missingHint(repo.path) : repo.path
                }
              >
                {repo.name}
              </span>
              <WindowOwnerBadge owner={windowOwner} />
              {repo.missing && (
                <span className="shrink-0 text-meta font-normal text-muted-foreground">
                  {copy.repo.missing}
                </span>
              )}
              {collapsed && (
                <CollapsedSummary
                  id={`repo-summary-${repo.id}`}
                  kind="repo"
                  summary={summary}
                />
              )}
            </button>
          </ContextMenuTrigger>
          <ContextMenuContent className="min-w-44">
            <ContextMenuItem
              onSelect={() => {
                setEditingIcon(true);
              }}
            >
              <ImageIcon aria-hidden />
              {sidebarIconCopy.change}
            </ContextMenuItem>
            <ContextMenuItem onSelect={() => askMove({ kind: "repo", repo })}>
              {copy.repo.moveToFolder}
            </ContextMenuItem>
            <ContextMenuItem onSelect={() => void refreshWorktrees(repo.id)}>
              {copy.repo.refresh}
            </ContextMenuItem>
            <WindowMenu
              claim={{ kind: "project", id: repo.id }}
              variant="context"
            />
            <ContextMenuSeparator />
            <ContextMenuItem
              variant="destructive"
              onSelect={() => askRemoveRepo(repo)}
            >
              {copy.repo.removeFromList}
            </ContextMenuItem>
          </ContextMenuContent>
        </ContextMenu>
        <div className="pointer-events-none absolute top-0.5 right-1 flex items-center gap-0.5 rounded-md bg-sidebar opacity-0 transition-opacity group-has-[:focus-visible]/repo:opacity-100 group-hover/repo:opacity-100">
          <TooltipIconButton
            className="pointer-events-auto"
            label={copy.repo.newWorktree}
            shortcut={shortcutLabel("newWorktree")}
            onClick={() => openNewWorktree(repo.id)}
          >
            <PlusIcon />
          </TooltipIconButton>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <TooltipIconButton
                label={copy.repo.actions(repo.name)}
                ref={menuTrigger}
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
              <DropdownMenuItem
                variant="destructive"
                onSelect={() => askRemoveRepo(repo)}
              >
                {copy.repo.removeFromList}
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
          <span
            aria-hidden
            className="pointer-events-none grid size-6 place-items-center text-muted-foreground"
          >
            <CaretRightIcon
              data-icon="chevron-right"
              className={cn(
                "size-3.5 transition-transform",
                !collapsed && "rotate-90",
              )}
            />
          </span>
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
      {!collapsed && (
        <ul className="grid grid-cols-1 gap-1">
          {worktrees.map((worktree) => (
            <WorktreeGroup
              key={worktree.path}
              repoId={repo.id}
              worktree={worktree}
              selected={worktree.path === selectedPath}
              runningCount={runningByPath.get(worktree.path) ?? 0}
              agents={agentsByPath.get(worktree.path) ?? []}
              windowOwner={worktreeOwners?.[worktree.path]}
              onSelect={() => onSelectWorktree(worktree.path)}
            />
          ))}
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
    before.worktreeOwners === after.worktreeOwners &&
    same(before.pending, after.pending) &&
    before.summary.projects === after.summary.projects &&
    before.summary.worktrees === after.summary.worktrees &&
    before.summary.runningAgents === after.summary.runningAgents &&
    before.summary.needingYou === after.summary.needingYou
  );
});
