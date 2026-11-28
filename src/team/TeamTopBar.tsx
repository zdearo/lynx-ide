import { memo, type ReactNode } from "react";
import {
  ArrowsInIcon,
  ArrowsOutIcon,
  SidebarSimpleIcon,
  MagnifyingGlassIcon,
} from "@phosphor-icons/react";
import {
  PencilSimpleIcon,
  PlusIcon,
  TerminalWindowIcon,
} from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { shortcutLabel } from "@/platform-shortcuts";
import { useTeamStore } from "@/team/team-store";
import { copy } from "@/ui-copy";
import { startShellInSelectedWorktree } from "@/terminal/terminal-actions";
import { WIDE_LAYOUT_QUERY } from "@/hooks/layout-queries";
import { useNavigationStore } from "@/navigation/navigation-store";

/** The bar above the team, in place of the terminal tabs: the worktree, its summary and the team's actions. */
export const TeamTopBar = memo(TeamTopBarBase);

function TeamTopBarBase({
  path,
  onToggleSidebar,
  showTeamActions,
  children,
}: {
  path: string | null;
  onToggleSidebar: () => void;
  showTeamActions: boolean;
  children: ReactNode;
}) {
  return (
    <div className="flex h-9 shrink-0 items-center gap-1 border-b border-hairline bg-sidebar px-1.5">
      <TooltipIconButton
        label={copy.sidebar.toggle}
        shortcut={shortcutLabel("toggleSidebar")}
        onClick={onToggleSidebar}
      >
        <SidebarSimpleIcon />
      </TooltipIconButton>
      <TooltipIconButton
        label={copy.sidebar.search}
        onClick={() => {
          useNavigationStore
            .getState()
            .showProjects(window.matchMedia(WIDE_LAYOUT_QUERY).matches);
          requestAnimationFrame(() =>
            document
              .querySelector<HTMLInputElement>("[data-project-search]")
              ?.focus(),
          );
        }}
      >
        <MagnifyingGlassIcon />
      </TooltipIconButton>
      {children}
      {showTeamActions && path && (
        <div className="ml-auto flex items-center gap-0.5">
          <TooltipIconButton
            label={copy.team.newShell}
            onClick={() => void startShellInSelectedWorktree()}
          >
            <TerminalWindowIcon />
          </TooltipIconButton>
          <TooltipIconButton
            label={copy.team.note.create}
            onClick={() => useTeamStore.getState().startNote()}
          >
            <PencilSimpleIcon />
          </TooltipIconButton>
          <TooltipIconButton
            label={copy.team.recruit}
            disabled={!path}
            onClick={() => useTeamStore.getState().setAddOpen(true)}
          >
            <PlusIcon />
          </TooltipIconButton>
          <TooltipIconButton
            label={copy.team.openAll}
            disabled={!path}
            onClick={() => useTeamStore.getState().openAll()}
          >
            <TerminalWindowIcon />
          </TooltipIconButton>
          <TooltipIconButton
            label={copy.team.closeAll}
            disabled={!path}
            onClick={() => useTeamStore.getState().closeAll()}
          >
            <ArrowsInIcon />
          </TooltipIconButton>
          <TooltipIconButton
            label={copy.team.fit}
            onClick={() => useTeamStore.getState().fitMap?.()}
          >
            <ArrowsOutIcon />
          </TooltipIconButton>
        </div>
      )}
    </div>
  );
}
