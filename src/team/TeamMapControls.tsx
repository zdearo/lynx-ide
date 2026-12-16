import {
  AndroidLogoIcon,
  ArrowsOutIcon,
  BrowsersIcon,
  LinkSimpleIcon,
  UserPlusIcon,
} from "@phosphor-icons/react";
import { useState } from "react";
import { toast } from "sonner";
import { useStore, type StoreApi } from "zustand";

import {
  MinusIcon,
  PencilSimpleIcon,
  PlusIcon,
  TerminalWindowIcon,
} from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { useDialogStore } from "@/dialog-store";
import { createWorkspaceBrowser } from "@/team/team-browser";
import { useEmulatorStore } from "@/emulator/emulator-store";
import { useTeamStore } from "@/team/team-store";
import { startShellInSelectedWorktree } from "@/terminal/terminal-actions";
import { copy } from "@/ui-copy";
import { emulatorCopy } from "@/ui-copy/emulator";
import { teamBrowserCopy } from "@/ui-copy/team-browser";
import { remoteCopy } from "@/ui-copy/remote";
import { useSelectedWorktree } from "@/workspace/worktrees/use-selected-worktree";

/** How much one zoom button changes the zoom: the reference's step. */
const ZOOM_STEP = 1.16;

export function TeamMapActions({ worktree }: { worktree?: string } = {}) {
  const selected = useSelectedWorktree();
  const currentWorktree = worktree ?? selected?.worktree.path ?? null;
  const [creatingBrowser, setCreatingBrowser] = useState(false);
  const remoteWorktree = selected?.worktree.destination
    ? selected.worktree
    : null;
  const control = "h-[30px] w-[34px] border border-hairline bg-sidebar px-0";
  const addBrowser = () => {
    if (!currentWorktree || creatingBrowser) return;
    setCreatingBrowser(true);
    void createWorkspaceBrowser(currentWorktree)
      .then((instance) => {
        if (!instance) toast.error(teamBrowserCopy.teamBrowser.createFailed);
      })
      .catch(() => toast.error(teamBrowserCopy.teamBrowser.createFailed))
      .finally(() => setCreatingBrowser(false));
  };
  return (
    <div
      role="group"
      aria-label={copy.team.mapActionsLabel}
      className="absolute top-2.5 left-1/2 z-10 flex -translate-x-1/2 items-center gap-1 rounded-lg border border-hairline bg-sidebar p-1"
    >
      <TooltipIconButton
        label={copy.team.newTerminal}
        size="default"
        className={control}
        onClick={() => void startShellInSelectedWorktree()}
      >
        <TerminalWindowIcon />
      </TooltipIconButton>
      <TooltipIconButton
        label={teamBrowserCopy.teamBrowser.newBrowser}
        size="default"
        className={control}
        disabled={!currentWorktree || creatingBrowser}
        onClick={addBrowser}
      >
        <BrowsersIcon />
      </TooltipIconButton>
      <TooltipIconButton
        label={emulatorCopy.emulator.add}
        size="default"
        className={control}
        disabled={!currentWorktree}
        onClick={() => {
          if (currentWorktree)
            useEmulatorStore.getState().openAdd(currentWorktree);
        }}
      >
        <AndroidLogoIcon />
      </TooltipIconButton>
      <TooltipIconButton
        label={copy.team.note.create}
        size="default"
        className={control}
        onClick={() => useTeamStore.getState().startNote({ pinToMap: true })}
      >
        <PencilSimpleIcon />
      </TooltipIconButton>
      <TooltipIconButton
        label={copy.team.recruit}
        size="default"
        className={control}
        onClick={() => useTeamStore.getState().setAddOpen(true)}
      >
        <UserPlusIcon />
      </TooltipIconButton>
      {remoteWorktree && (
        <TooltipIconButton
          label={remoteCopy.worktreePreview}
          size="default"
          className={control}
          onClick={() =>
            useDialogStore.getState().askWorktreePreview(remoteWorktree)
          }
        >
          <LinkSimpleIcon />
        </TooltipIconButton>
      )}
    </div>
  );
}

/** The zoom controls at the bottom left of the map: zoom out, the zoom in per cent, zoom in, and fit the team. */
export function TeamZoomControls({
  percent,
  onZoom,
  onFit,
}: {
  percent: StoreApi<number>;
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
      <ZoomReadout percent={percent} />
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

function ZoomReadout({ percent }: { percent: StoreApi<number> }) {
  return (
    <output className="w-11 text-center font-mono text-meta text-muted-foreground tabular-nums">
      {useStore(percent)}%
    </output>
  );
}
