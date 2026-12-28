import { memo, type ReactNode } from "react";
import { GitBranchIcon, SidebarSimpleIcon } from "@phosphor-icons/react";

import type { WorktreeInfo } from "@/bindings";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { shortcutLabel } from "@/platform-shortcuts";
import { copy } from "@/ui-copy";
import { useWorkspaceStore } from "@/workspace/workspace-store";

/** The bar above the team, in place of the terminal tabs: the worktree's branch, then the open files. */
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
    <header className="flex h-[45px] shrink-0 items-center gap-3 border-b border-hairline bg-sidebar px-3 max-[1120px]:gap-1.5 max-[580px]:px-1.5">
      <TooltipIconButton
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
          className="flex h-8 min-w-0 max-w-[min(42%,14rem)] shrink-0 items-center gap-1.5 rounded-md px-2 text-ui font-semibold hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:outline-ring"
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
      <div className="ml-auto flex shrink-0 items-center gap-1">{actions}</div>
    </header>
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
