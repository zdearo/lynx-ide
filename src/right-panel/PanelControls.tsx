import { SidebarSimpleIcon } from "@phosphor-icons/react";

import { TooltipIconButton } from "@/components/TooltipIconButton";
import { shortcutLabel } from "@/platform-shortcuts";
import { RIGHT_PANEL_TABS } from "@/right-panel/right-panel-tabs";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { copy } from "@/ui-copy";

/** The top bar's way into the side panel: one button per section, then the panel itself. */
export function PanelControls() {
  const open = useRightPanelStore((state) => state.dockedOpen);
  const section = useRightPanelStore((state) => state.workspaceSection);
  const state = useRightPanelStore.getState();

  return (
    <>
      {RIGHT_PANEL_TABS.map(({ id, label, icon: Icon }) => {
        const shown = open && section === id;
        return (
          <TooltipIconButton
            size="icon"
            key={id}
            label={copy.rightPanel.openSection(label)}
            aria-pressed={shown}
            className={shown ? "bg-sidebar-accent" : "max-[580px]:hidden"}
            onClick={() => {
              // Pressing the section on screen again goes back to the overview.
              if (shown) return state.selectSection(null);
              state.selectSection(id);
              state.openDocked();
            }}
          >
            <Icon />
          </TooltipIconButton>
        );
      })}
      <TooltipIconButton
        size="icon"
        label={copy.rightPanel.toggle}
        shortcut={shortcutLabel("toggleFilesPanel")}
        aria-expanded={open}
        aria-controls="workspace-context"
        onClick={() => state.toggle(true)}
      >
        <SidebarSimpleIcon mirrored />
      </TooltipIconButton>
    </>
  );
}
