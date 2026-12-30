import type { ReactNode } from "react";
import { GitBranchIcon, SidebarSimpleIcon } from "@phosphor-icons/react";

import type { WorktreeInfo } from "@/bindings";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { TopStripContent } from "@/navigation/TopStrip";
import { shortcutLabel } from "@/platform-shortcuts";
import { copy } from "@/ui-copy";
import { useWorkspaceStore } from "@/workspace/workspace-store";

/** What the workspace puts in the window's top strip: the worktree's branch and the actions. */
export function WorkspaceTopBar({
  path,
  onToggleSidebar,
  actions,
  context,
}: {
  path: string | null;
  onToggleSidebar: () => void;
  actions?: ReactNode;
  /** A secondary window's own navigation, in place of the sidebar toggle and the branch. */
  context?: ReactNode;
}) {
  const branch = useWorkspaceStore((state) => branchOf(state.worktrees, path));
  return (
    <>
      <TopStripContent slot="page">
        {context ?? (
          <>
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
              <span className="flex h-7 min-w-0 items-center gap-1.5 px-2 text-ui font-medium">
                <GitBranchIcon
                  aria-hidden
                  className="size-3.5 shrink-0 text-muted-foreground"
                />
                <span className="truncate">{branch}</span>
              </span>
            )}
          </>
        )}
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
