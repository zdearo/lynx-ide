import { ArrowLeftIcon, ArrowsOutIcon } from "@phosphor-icons/react";
import { useEffect, useRef } from "react";

import { useBrowserStore } from "@/browser/browser-store";
import { ChangesPanel } from "@/changes/ChangesPanel";
import { XIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { FilesPanel, FilesPanelActions } from "@/files/FilesPanel";
import { cn } from "@/lib/utils";
import { PullRequestPanel } from "@/pull-request/PullRequestPanel";
import { RIGHT_PANEL_TABS } from "@/right-panel/right-panel-tabs";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { WorkspaceOverview } from "@/right-panel/WorkspaceOverview";
import { useTeamStore } from "@/team/team-store";
import { copy } from "@/ui-copy";

/**
 * The side panel, a column beside the workspace: opening it narrows the central area. Its width is the workspace's
 * `--workspace-context-width`. The top bar opens and closes it.
 */
export function WorkspaceContext() {
  const open = useRightPanelStore((state) => state.dockedOpen);
  const section = useRightPanelStore((state) => state.workspaceSection);
  const tab = RIGHT_PANEL_TABS.find((candidate) => candidate.id === section);
  const Panel = tab?.panel;
  const state = useRightPanelStore.getState();
  useOpenOnPick();

  return (
    <div
      data-context-panel
      data-open={open}
      className={cn("flex min-h-0 shrink-0 flex-col", !open && "hidden")}
    >
      <aside
        id="workspace-context"
        aria-label={copy.rightPanel.label}
        inert={!open}
        className="flex min-h-0 w-(--workspace-context-width,282px) flex-1 flex-col overflow-hidden border-l border-hairline bg-sidebar text-sidebar-foreground"
      >
        {open &&
          (section ? (
            <>
              <header className="flex shrink-0 items-center gap-2 px-3 py-2.5">
                <TooltipIconButton
                  label={copy.rightPanel.back}
                  onClick={() => state.selectSection(null)}
                >
                  <ArrowLeftIcon weight="regular" />
                </TooltipIconButton>
                <h2 className="min-w-0 flex-1 truncate text-ui font-semibold">
                  {tab?.label ?? copy.rightPanel.label}
                </h2>
                {(section === "changes" ||
                  section === "pull-request" ||
                  section === "notes") && (
                  <TooltipIconButton
                    label={copy.rightPanel.expand(tab?.label ?? "")}
                    data-expand-workspace-notes={
                      section === "notes" ? "" : undefined
                    }
                    onClick={() => {
                      useBrowserStore.getState().setOpen(false);
                      state.expandSection(section);
                      // Notes returns to this same open panel. Other expanded views keep their existing behavior.
                      if (section !== "notes") state.toggle(true);
                    }}
                  >
                    <ArrowsOutIcon weight="regular" />
                  </TooltipIconButton>
                )}
                {section === "files" && (
                  <div className="flex items-center">
                    <FilesPanelActions />
                  </div>
                )}
                <TooltipIconButton
                  label={copy.rightPanel.close}
                  onClick={() => state.toggle(true)}
                >
                  <XIcon />
                </TooltipIconButton>
              </header>
              <div
                className={cn(
                  "flex min-h-0 flex-1 flex-col",
                  section === "changes" || section === "notes"
                    ? "overflow-hidden"
                    : "overflow-y-auto",
                )}
              >
                {section === "files" ? (
                  <FilesPanel embedded />
                ) : section === "changes" ? (
                  <ChangesPanel embedded compact />
                ) : section === "pull-request" ? (
                  <PullRequestPanel embedded />
                ) : (
                  Panel && <Panel />
                )}
              </div>
            </>
          ) : (
            <WorkspaceOverview />
          ))}
      </aside>
    </div>
  );
}

/**
 * Picking a member or a note on the map opens the side panel, as the prototype's selectNode does. Only a change opens
 * it: a pick that was already there when the panel mounted leaves the panel as it was left.
 */
function useOpenOnPick() {
  const picks = useTeamStore((state) => state.pickSerial);
  const previous = useRef(picks);
  useEffect(() => {
    if (picks === previous.current) return;
    previous.current = picks;
    const panel = useRightPanelStore.getState();
    panel.openDocked();
    panel.selectSection(useTeamStore.getState().selectedNote ? "notes" : null);
  }, [picks]);
}
