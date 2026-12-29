import {
  CheckIcon,
  ClockIcon,
  PlusIcon,
  SidebarSimpleIcon,
  XCircleIcon,
} from "@phosphor-icons/react";

import { currentPresets } from "@/agents/agent-catalog-store";
import { useBrowserInUse } from "@/browser/use-worktree-browsers";
import { useChangesStore } from "@/changes/changes-store";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { cn } from "@/lib/utils";
import { shortcutLabel } from "@/platform-shortcuts";
import { usePullRequestStore } from "@/pull-request/pull-request-store";
import { countChecks } from "@/pull-request/pull-request-view";
import { startPreset } from "@/terminal/terminal-actions";
import { copy } from "@/ui-copy";

import { useWorkTabs } from "./use-work-tabs";
import { shownTab, useWorkAreaStore } from "./work-area-store";
import { ITEM_SECTIONS, VIEW_SECTIONS } from "./work-sections";
import { WorkTabs } from "./WorkTabs";

/**
 * The work area's place in the top strip: the worktree's views, always there, then what was
 * opened, lined up with the area's column.
 */
export function WorkHeader({ worktree }: { worktree: string }) {
  const open = useWorkAreaStore((state) => state.open);
  const width = useWorkAreaStore((state) => state.areaWidth);
  const picked = useWorkAreaStore((state) => state.active[worktree]);
  const tabs = useWorkTabs(worktree);
  const shown = shownTab(
    tabs.map((tab) => tab.key),
    picked,
  );
  const browserInUse = useBrowserInUse(worktree);
  // The dot goes on the browser's tab; with no tab on screen, on the area's button.
  const dotOnToggle =
    browserInUse &&
    !(open && tabs.some((tab) => tab.key === "section:browser"));

  return (
    <div
      className="flex min-w-0 items-center gap-1"
      style={open && width ? { width } : undefined}
    >
      <Views worktree={worktree} />
      {open && (
        <>
          {tabs.length > 0 && (
            <span aria-hidden className="mx-1 h-4 w-px shrink-0 bg-hairline" />
          )}
          <WorkTabs tabs={tabs} shown={shown} />
        </>
      )}
      <AddItem worktree={worktree} />
      <TooltipIconButton
        size="icon"
        label={
          dotOnToggle ? copy.rightPanel.browser.inUse : copy.workArea.toggle
        }
        shortcut={shortcutLabel("toggleFilesPanel")}
        aria-expanded={open}
        aria-controls="work-area"
        className="relative ml-auto"
        onClick={() => useWorkAreaStore.getState().setOpen(!open)}
      >
        <SidebarSimpleIcon mirrored />
        {dotOnToggle && (
          <span
            aria-hidden
            className="absolute top-1 right-1 size-1.5 rounded-full bg-live"
          />
        )}
      </TooltipIconButton>
    </div>
  );
}

/** One button per view. The one on screen says its name. */
function Views({ worktree }: { worktree: string }) {
  const open = useWorkAreaStore((state) => state.open);
  const picked = useWorkAreaStore((state) => state.active[worktree]);
  const changed = useChangesStore(
    (state) => state.byWorktree[worktree]?.files.length ?? 0,
  );
  // shortcut: known only after the view was opened once; asking `gh` on every worktree
  // would cost a network call each time the selection moves.
  const pullRequest = usePullRequestStore((state) => {
    const view = state.byWorktree[worktree];
    return view?.status === "ready" ? view.pullRequest : null;
  });
  const checks = pullRequest ? countChecks(pullRequest.checks) : null;

  return VIEW_SECTIONS.map(({ id, label, icon: Icon }) => {
    const active = open && picked === `section:${id}`;
    return (
      <Button
        key={id}
        variant="ghost"
        aria-pressed={active}
        aria-label={label}
        title={label}
        className={cn(
          "shrink-0 gap-1.5 px-1.5",
          active ? "bg-sidebar-accent" : "max-[580px]:hidden",
        )}
        onClick={() => useWorkAreaStore.getState().show(worktree, id)}
      >
        <Icon />
        {active && <span className="max-[1120px]:hidden">{label}</span>}
        {id === "changes" && changed > 0 && (
          <span className="text-meta text-muted-foreground tabular-nums">
            {changed}
          </span>
        )}
        {id === "pull-request" &&
          checks &&
          (checks.failed > 0 ? (
            <XCircleIcon aria-hidden className="size-3 text-destructive" />
          ) : checks.pending > 0 ? (
            <ClockIcon aria-hidden className="size-3 text-attention" />
          ) : checks.passed > 0 ? (
            <CheckIcon aria-hidden className="size-3 text-live" />
          ) : null)}
      </Button>
    );
  });
}

/** Opens one more thing: a terminal or an agent, the browser, the emulator. */
function AddItem({ worktree }: { worktree: string }) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <TooltipIconButton size="icon" label={copy.workArea.add}>
          <PlusIcon />
        </TooltipIconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="min-w-48">
        {currentPresets().map((preset) => (
          <DropdownMenuItem
            key={preset.label}
            onSelect={() => void startPreset(worktree, preset)}
          >
            {preset.label}
            {preset.command === null && (
              <DropdownMenuShortcut>
                {shortcutLabel("toggleTerminal")}
              </DropdownMenuShortcut>
            )}
          </DropdownMenuItem>
        ))}
        <DropdownMenuSeparator />
        {ITEM_SECTIONS.map((section) => (
          <DropdownMenuItem
            key={section.id}
            onSelect={() =>
              useWorkAreaStore.getState().show(worktree, section.id)
            }
          >
            <section.icon aria-hidden />
            {section.label}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
