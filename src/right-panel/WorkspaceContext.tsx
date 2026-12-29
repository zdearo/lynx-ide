import { useEffect, useRef } from "react";

import { ChangesPanel } from "@/changes/ChangesPanel";
import { FilesPanel } from "@/files/FilesPanel";
import { cn } from "@/lib/utils";
import { SidebarTrack } from "@/components/SidebarTrack";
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
  useOpenOnPick();
  // A page needs more room than a list: its toolbar does not fit the usual width.
  const width =
    section === "browser"
      ? "w-[min(26rem,40vw)]"
      : "w-(--workspace-context-width,282px)";

  return (
    <SidebarTrack
      data-context-panel
      data-open={open}
      open={open}
      side="right"
      widthClass={width}
    >
      {(present) => (
        <aside
          id="workspace-context"
          aria-label={copy.rightPanel.label}
          inert={!open}
          className={cn(
            "surface-block flex min-h-0 flex-1 flex-col bg-sidebar text-sidebar-foreground",
            width,
          )}
        >
          {present &&
            (section ? (
              <>
                {/* The title is for screen readers; the pressed button in the top strip says it on screen. */}
                <h2 className="sr-only">
                  {tab?.label ?? copy.rightPanel.label}
                </h2>
                <div
                  className={cn(
                    "flex min-h-0 flex-1 flex-col",
                    section !== "files" && section !== "pull-request"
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
      )}
    </SidebarTrack>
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
