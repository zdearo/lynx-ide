import { lazy, Suspense } from "react";
import {
  BrowsersIcon,
  FolderSimpleIcon,
  PlugsConnectedIcon,
  SidebarSimpleIcon,
  UsersThreeIcon,
} from "@phosphor-icons/react";

import type { BotActivityPanel } from "@/bots/activity/BotActivityPanel";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { shortcutLabel } from "@/platform-shortcuts";
import { copy } from "@/ui-copy";
import { AreaFrame } from "@/work-area/WorkArea";
import { useWorkAreaStore, type BotTab } from "@/work-area/work-area-store";

const ActivityPanel = lazy(() =>
  import("@/bots/activity/BotActivityPanel").then(({ BotActivityPanel }) => ({
    default: BotActivityPanel,
  })),
);
const BotFiles = lazy(() =>
  import("@/bots/home/BotHomePanel").then(({ BotHomePanel }) => ({
    default: BotHomePanel,
  })),
);
const BotConnections = lazy(() =>
  import("@/bots/connections/BotConnectionsPanel").then(
    ({ BotConnectionsPanel }) => ({ default: BotConnectionsPanel }),
  ),
);
const BrowserSection = lazy(() =>
  import("@/browser/BrowserSection").then(({ BrowserSection }) => ({
    default: BrowserSection,
  })),
);

const text = copy.bots.activity;
const TABS = [
  { id: "work", label: text.tab, Icon: UsersThreeIcon },
  { id: "files", label: text.files, Icon: FolderSimpleIcon },
  { id: "connections", label: text.connections, Icon: PlugsConnectedIcon },
  { id: "browser", label: copy.rightPanel.browser.tab, Icon: BrowsersIcon },
] as const;

/** A channel has no files, connections or browser of its own. */
const tabsOf = (bot: boolean) => (bot ? TABS : TABS.slice(0, 1));

/** The bot's work area in the top strip: its views, and the button that shows or hides it. */
export function BotWorkHeader({ bot, needs }: { bot: boolean; needs: number }) {
  const open = useWorkAreaStore((state) => state.open);
  const width = useWorkAreaStore((state) => state.areaWidth);
  const picked = useWorkAreaStore((state) => state.botTab);
  return (
    <div
      className="ml-auto flex min-w-0 shrink-0 items-center gap-1"
      style={open && width ? { width } : undefined}
    >
      {tabsOf(bot).map(({ id, label, Icon }) => {
        const active = open && (bot ? picked === id : id === "work");
        const count = id === "work" ? needs : 0;
        return (
          <Button
            key={id}
            variant="ghost"
            aria-pressed={active}
            aria-label={count ? `${label}: ${text.needsCount(count)}` : label}
            title={label}
            className={cn(
              "relative shrink-0 gap-1.5 px-1.5",
              active ? "bg-sidebar-accent" : "max-[580px]:hidden",
              // With something waiting, its way in is never hidden.
              count > 0 && "max-[580px]:flex",
            )}
            onClick={() => useWorkAreaStore.getState().showBotTab(id as BotTab)}
          >
            <Icon />
            {active && <span className="max-[1120px]:hidden">{label}</span>}
            {count > 0 && (
              <span aria-hidden className="text-meta text-warning tabular-nums">
                {count}
              </span>
            )}
          </Button>
        );
      })}
      <TooltipIconButton
        size="icon"
        label={copy.workArea.toggle}
        shortcut={shortcutLabel("toggleFilesPanel")}
        aria-expanded={open}
        aria-controls="work-area"
        className="ml-auto"
        onClick={() => useWorkAreaStore.getState().setOpen(!open)}
      >
        <SidebarSimpleIcon mirrored />
      </TooltipIconButton>
    </div>
  );
}

/** What is beside a bot's conversation, or a channel's: the same block as a worktree's work area. */
export function BotWorkArea({
  bot,
  closing = false,
  activity,
  onTriggers,
}: {
  bot: string | null;
  closing?: boolean;
  activity: React.ComponentProps<typeof BotActivityPanel>;
  onTriggers?: (opener: HTMLButtonElement) => void;
}) {
  const picked = useWorkAreaStore((state) => state.botTab);
  const tab = bot ? picked : "work";
  return (
    <AreaFrame label={text.sections} closing={closing}>
      <div className="absolute inset-0 flex min-h-0 flex-col">
        <Suspense
          fallback={
            <p
              role="status"
              className="px-3 py-4 text-meta text-muted-foreground"
            >
              {text.loadingSection}
            </p>
          }
        >
          {tab === "work" || !bot ? (
            <ActivityPanel {...activity} />
          ) : tab === "browser" ? (
            <BrowserSection bot={bot} />
          ) : (
            <div key={bot} className="min-h-0 flex-1 overflow-y-auto">
              {tab === "files" ? (
                <BotFiles botId={bot} />
              ) : (
                <BotConnections
                  botId={bot}
                  onTriggers={(button) => onTriggers?.(button)}
                />
              )}
            </div>
          )}
        </Suspense>
      </div>
    </AreaFrame>
  );
}
