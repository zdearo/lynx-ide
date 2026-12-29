import { ArrowsOutIcon } from "@phosphor-icons/react";

import { useBrowserStore } from "@/browser/browser-store";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import {
  useRightPanelStore,
  type ExpandedSection,
} from "@/right-panel/right-panel-store";
import { copy } from "@/ui-copy";

const LABELS: Record<ExpandedSection, string> = {
  changes: copy.changes.title,
  "pull-request": copy.pullRequest.tab,
  notes: copy.team.note.tab,
};

/** Takes a side panel section to the whole workspace. Each section places it in a row it already has. */
export function ExpandSectionButton({ section }: { section: ExpandedSection }) {
  return (
    <TooltipIconButton
      label={copy.rightPanel.expand(LABELS[section])}
      data-expand-workspace-notes={section === "notes" ? "" : undefined}
      onClick={() => {
        const panel = useRightPanelStore.getState();
        useBrowserStore.getState().setOpen(false);
        panel.expandSection(section);
        // Notes returns to this same open panel. The other expanded views close it.
        if (section !== "notes") panel.toggle(true);
      }}
    >
      <ArrowsOutIcon />
    </TooltipIconButton>
  );
}
