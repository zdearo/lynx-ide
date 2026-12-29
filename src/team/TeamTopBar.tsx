import { memo, type ReactNode } from "react";
import { GitBranchIcon, SidebarSimpleIcon } from "@phosphor-icons/react";

import type { WorktreeInfo } from "@/bindings";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { TopStripContent } from "@/navigation/TopStrip";
import { shortcutLabel } from "@/platform-shortcuts";
import { copy } from "@/ui-copy";
import { useWorkspaceStore } from "@/workspace/workspace-store";

/** What the workspace puts in the window's top strip: the worktree's branch, the open files and the actions. */
export const TeamTopBar = memo(TeamTopBarBase);

function TeamTopBarBase({
  path,
  onToggleSidebar,
  onReturn,
  current,
  actions,
  children,
}: {
  path: string | null;
  onToggleSidebar: () => void;
  onReturn: () => void;
  current: boolean;
  actions?: ReactNode;
  children: ReactNode;
}) {
  const branch = useWorkspaceStore((state) => branchOf(state.worktrees, path));
  return (
    <>
      <TopStripContent slot="page">
        <TooltipIconButton
          size="icon"
          label={copy.sidebar.toggle}
          shortcut={shortcutLabel("toggleSidebar")}
          className="min-[581px]:hidden"
          onClick={onToggleSidebar}
        >
          <SidebarSimpleIcon />
        </TooltipIconButton>
        {branch && (
          <button
            type="button"
            className="flex h-7 min-w-0 max-w-[min(42%,14rem)] shrink-0 items-center gap-1.5 rounded-md px-2 text-ui font-medium hover:bg-muted focus-visible:outline-2 focus-visible:outline-ring group-has-[[role=tablist]]/strip:aria-[current=page]:bg-muted"
            title={copy.team.switchToTeam}
            aria-label={copy.team.switchToTeamFor(branch)}
            aria-current={current ? "page" : undefined}
            onClick={onReturn}
          >
            <GitBranchIcon
              aria-hidden
              className="size-3.5 shrink-0 text-muted-foreground"
            />
            <span className="truncate">{branch}</span>
          </button>
        )}
        {children}
      </TopStripContent>
      <TopStripContent slot="controls">{actions}</TopStripContent>
    </>
  );
}

/** The branch of the worktree at `path`; its folder name when HEAD is detached. */
function branchOf(
  worktrees: Record<string, WorktreeInfo[]>,
  path: string | null,
): string | null {
  if (!path) return null;
  const worktree = Object.values(worktrees)
    .flat()
    .find((item) => item.path === path);
  return worktree ? (worktree.branch ?? worktree.name) : null;
}
