import { SidebarSimpleIcon } from "@phosphor-icons/react";

import { useBrowserInUse } from "@/browser/use-worktree-browsers";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { shortcutLabel } from "@/platform-shortcuts";
import { RIGHT_PANEL_TABS } from "@/right-panel/right-panel-tabs";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { cn } from "@/lib/utils";
import { closeWide } from "@/right-panel/close-wide";
import { copy } from "@/ui-copy";
import { useWorkspaceStore } from "@/workspace/workspace-store";

/** The top bar's way into the side panel: one button per section, then the panel itself. */
export function PanelControls() {
  const open = useRightPanelStore((state) => state.dockedOpen);
  const section = useRightPanelStore((state) => state.workspaceSection);
  const expanded = useRightPanelStore((state) => state.expandedSection);
  const path = useWorkspaceStore((state) => state.selectedWorktreePath);
  const browserInUse = useBrowserInUse(path);
  const state = useRightPanelStore.getState();

  return (
    <>
      {RIGHT_PANEL_TABS.map(({ id, label, icon: Icon }) => {
        const shown = expanded ? expanded === id : open && section === id;
        const inUse = id === "browser" && browserInUse;
        return (
          <TooltipIconButton
            size="icon"
            key={id}
            label={
              inUse
                ? copy.rightPanel.browser.inUse
                : copy.rightPanel.openSection(label)
            }
            aria-pressed={shown}
            className={cn(
              "relative",
              shown ? "bg-sidebar-accent" : "max-[580px]:hidden",
            )}
            onClick={() => {
              // Pressing what is expanded brings it back to the side panel.
              if (expanded) closeWide(path);
              // Pressing the section on screen again goes back to the overview.
              else if (shown) return state.selectSection(null);
              state.selectSection(id);
              state.openDocked();
            }}
          >
            <Icon />
            {inUse && (
              <span
                aria-hidden
                className="absolute top-1 right-1 size-1.5 rounded-full bg-live"
              />
            )}
          </TooltipIconButton>
        );
      })}
      <TooltipIconButton
        size="icon"
        label={copy.rightPanel.toggle}
        shortcut={shortcutLabel("toggleFilesPanel")}
        aria-expanded={open}
        aria-controls="workspace-context"
        onClick={() => (expanded ? closeWide(path) : state.toggle(true))}
      >
        <SidebarSimpleIcon mirrored />
      </TooltipIconButton>
    </>
  );
}
