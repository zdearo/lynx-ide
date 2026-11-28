import {
  ArrowsInIcon,
  ArrowsOutIcon,
  MagnifyingGlassIcon,
  UserPlusIcon,
} from "@phosphor-icons/react";

import {
  MinusIcon,
  PencilSimpleIcon,
  PlusIcon,
  TerminalWindowIcon,
} from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { WIDE_LAYOUT_QUERY } from "@/hooks/layout-queries";
import { useNavigationStore } from "@/navigation/navigation-store";
import { useTeamStore } from "@/team/team-store";
import { startShellInSelectedWorktree } from "@/terminal/terminal-actions";
import { copy } from "@/ui-copy";

/** How much one zoom button changes the zoom: the reference's step. */
const ZOOM_STEP = 1.16;

/** Shows the projects panel with its search focused, as the lens beside New terminal does. */
function showProjectSearch() {
  useNavigationStore
    .getState()
    .showProjects(window.matchMedia(WIDE_LAYOUT_QUERY).matches);
  requestAnimationFrame(() =>
    document.querySelector<HTMLInputElement>("[data-project-search]")?.focus(),
  );
}

/** The team's actions over the top left of the map: a terminal, the project search, and the actions on the whole team. */
export function TeamMapActions() {
  return (
    <div
      role="group"
      aria-label={copy.team.mapActionsLabel}
      className="absolute top-3.5 left-4 z-10 flex items-center gap-1"
    >
      <Button
        variant="outline"
        size="sm"
        className="bg-card"
        onClick={() => void startShellInSelectedWorktree()}
      >
        <PlusIcon />
        {copy.team.newTerminal}
      </Button>
      <TooltipIconButton
        label={copy.sidebar.search}
        onClick={showProjectSearch}
      >
        <MagnifyingGlassIcon />
      </TooltipIconButton>
      <TooltipIconButton
        label={copy.team.note.create}
        onClick={() => useTeamStore.getState().startNote()}
      >
        <PencilSimpleIcon />
      </TooltipIconButton>
      <TooltipIconButton
        label={copy.team.recruit}
        onClick={() => useTeamStore.getState().setAddOpen(true)}
      >
        <UserPlusIcon weight="regular" />
      </TooltipIconButton>
      <TooltipIconButton
        label={copy.team.openAll}
        onClick={() => useTeamStore.getState().openAll()}
      >
        <TerminalWindowIcon />
      </TooltipIconButton>
      <TooltipIconButton
        label={copy.team.closeAll}
        onClick={() => useTeamStore.getState().closeAll()}
      >
        <ArrowsInIcon />
      </TooltipIconButton>
    </div>
  );
}

/** The zoom controls at the bottom left of the map: zoom out, the zoom in per cent, zoom in, and fit the team. */
export function TeamZoomControls({
  percent,
  onZoom,
  onFit,
}: {
  percent: number;
  onZoom: (factor: number) => void;
  onFit: () => void;
}) {
  return (
    <div
      role="group"
      aria-label={copy.team.zoomLabel}
      className="absolute bottom-4 left-4 z-10 flex items-center gap-0.5 rounded-lg border border-border bg-card p-0.75 shadow-[0_4px_18px_rgb(0_0_0/0.35)]"
    >
      <TooltipIconButton
        label={copy.team.zoomOut}
        onClick={() => onZoom(1 / ZOOM_STEP)}
      >
        <MinusIcon />
      </TooltipIconButton>
      <output className="w-11 text-center font-mono text-meta text-muted-foreground tabular-nums">
        {percent}%
      </output>
      <TooltipIconButton
        label={copy.team.zoomIn}
        onClick={() => onZoom(ZOOM_STEP)}
      >
        <PlusIcon />
      </TooltipIconButton>
      <TooltipIconButton label={copy.team.fit} onClick={onFit}>
        <ArrowsOutIcon />
      </TooltipIconButton>
    </div>
  );
}
