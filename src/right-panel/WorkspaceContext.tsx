import {
  ArrowLeftIcon,
  ArrowsOutIcon,
  SidebarSimpleIcon,
} from "@phosphor-icons/react";

import { ChangesPanel } from "@/changes/ChangesPanel";
import { XIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { FilesPanel } from "@/files/FilesPanel";
import { PullRequestPanel } from "@/pull-request/PullRequestPanel";
import { shortcutLabel } from "@/platform-shortcuts";
import { RIGHT_PANEL_TABS } from "@/right-panel/right-panel-tabs";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { copy } from "@/ui-copy";
import { useBrowserStore } from "@/browser/browser-store";

export function WorkspaceContext() {
  const open = useRightPanelStore((state) => state.dockedOpen);
  const section = useRightPanelStore((state) => state.workspaceSection);
  const tab = RIGHT_PANEL_TABS.find((candidate) => candidate.id === section);
  const Panel = tab?.panel;
  const state = useRightPanelStore.getState();

  return (
    <div
      data-context-panel
      data-browser-overlay={open}
      data-open={open}
      className={`pointer-events-none absolute inset-y-0 right-0 z-20 w-[min(18rem,calc(100%-3rem))] transition-transform duration-200 ease-out motion-reduce:transition-none ${open ? "translate-x-0" : "translate-x-full"}`}
    >
      <TooltipIconButton
        label={copy.rightPanel.toggle}
        shortcut={shortcutLabel("toggleFilesPanel")}
        aria-expanded={open}
        aria-controls="workspace-context"
        className="pointer-events-auto absolute top-2 -left-9 border border-hairline bg-sidebar"
        onClick={() => state.toggle(true)}
      >
        <SidebarSimpleIcon mirrored />
      </TooltipIconButton>
      <aside
        id="workspace-context"
        aria-label={copy.rightPanel.label}
        inert={!open}
        className="pointer-events-auto absolute inset-y-2 right-2 left-0 flex min-h-0 flex-col overflow-hidden rounded-lg border border-hairline bg-sidebar text-sidebar-foreground"
      >
        {open && (
          <>
            <header className="flex h-10 shrink-0 items-center gap-1 border-b border-hairline px-2">
              {tab && (
                <TooltipIconButton
                  label={copy.rightPanel.back}
                  onClick={() => state.selectSection(null)}
                >
                  <ArrowLeftIcon weight="regular" />
                </TooltipIconButton>
              )}
              <h2 className="min-w-0 flex-1 truncate text-ui font-semibold">
                {tab?.label ?? copy.rightPanel.label}
              </h2>
              {(section === "changes" || section === "pull-request") && (
                <TooltipIconButton
                  label={copy.rightPanel.expand(tab?.label ?? "")}
                  onClick={() => {
                    useBrowserStore.getState().setOpen(false);
                    state.expandSection(section);
                    state.toggle(true);
                  }}
                >
                  <ArrowsOutIcon weight="regular" />
                </TooltipIconButton>
              )}
              <TooltipIconButton
                label={copy.rightPanel.close}
                onClick={() => state.toggle(true)}
              >
                <XIcon />
              </TooltipIconButton>
            </header>
            <div className="min-h-0 flex-1">
              {section === "files" ? (
                <FilesPanel embedded />
              ) : section === "changes" ? (
                <ChangesPanel embedded />
              ) : section === "pull-request" ? (
                <PullRequestPanel embedded />
              ) : Panel ? (
                <Panel />
              ) : (
                <ul className="space-y-1 p-2">
                  {RIGHT_PANEL_TABS.map((candidate) => (
                    <li key={candidate.id}>
                      <button
                        type="button"
                        className="flex min-h-8 w-full items-center gap-2 rounded-md px-2 text-left text-ui hover:bg-sidebar-accent focus-visible:outline-2 focus-visible:outline-ring"
                        onClick={() => state.selectSection(candidate.id)}
                      >
                        <candidate.icon
                          aria-hidden
                          className="size-4 text-muted-foreground"
                        />
                        {candidate.label}
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          </>
        )}
      </aside>
    </div>
  );
}
