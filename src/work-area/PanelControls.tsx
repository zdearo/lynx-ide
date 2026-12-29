import { SidebarSimpleIcon, TerminalWindowIcon } from "@phosphor-icons/react";

import { useBrowserInUse } from "@/browser/use-worktree-browsers";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { cn } from "@/lib/utils";
import { shortcutLabel } from "@/platform-shortcuts";
import { copy } from "@/ui-copy";
import { useWorkspaceStore } from "@/workspace/workspace-store";

import { toggleTerminal } from "./toggle-terminal";
import { useWorkAreaStore } from "./work-area-store";
import { WORK_SECTIONS } from "./work-sections";

/** The top bar's way into the work area: the terminal, one button per section, then the area itself. */
export function PanelControls() {
  const open = useWorkAreaStore((state) => state.open);
  const path = useWorkspaceStore((state) => state.selectedWorktreePath);
  const picked = useWorkAreaStore((state) =>
    path ? state.active[path] : undefined,
  );
  const browserInUse = useBrowserInUse(path);

  return (
    <>
      <TooltipIconButton
        size="icon"
        label={copy.workArea.terminal}
        shortcut={shortcutLabel("toggleTerminal")}
        aria-pressed={open && picked?.startsWith("terminal:")}
        className="aria-pressed:bg-sidebar-accent"
        onClick={() => void toggleTerminal()}
      >
        <TerminalWindowIcon />
      </TooltipIconButton>
      {WORK_SECTIONS.map(({ id, label, icon: Icon }) => {
        const shown = open && picked === `section:${id}`;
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
              const path = useWorkspaceStore.getState().selectedWorktreePath;
              if (path) useWorkAreaStore.getState().show(path, id);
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
        label={copy.workArea.toggle}
        shortcut={shortcutLabel("toggleFilesPanel")}
        aria-expanded={open}
        aria-controls="work-area"
        onClick={() => useWorkAreaStore.getState().setOpen(!open)}
      >
        <SidebarSimpleIcon mirrored />
      </TooltipIconButton>
    </>
  );
}
