import { lazy, Suspense } from "react";
import type { BotSummary, ChannelSummary } from "@/bindings";
import { BotAvatar } from "@/bots/BotAvatar";
import {
  selectedBotOf,
  selectedChannelOf,
  useBotsStore,
} from "@/bots/bots-store";
import { ChatsIcon, SidebarSimpleIcon } from "@phosphor-icons/react";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { cn } from "@/lib/utils";
import { shortcutLabel } from "@/platform-shortcuts";
import {
  visibleBotPanelTabs,
  type BotPanelTabId,
} from "@/right-panel/bot-panel-tabs";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { copy } from "@/ui-copy";

// Chat brings the generative renderer and its controls; load it when a conversation opens.
const BotChat = lazy(() =>
  import("@/bots/BotChat").then(({ BotChat }) => ({ default: BotChat })),
);
const ChannelChat = lazy(() =>
  import("@/bots/ChannelChat").then(({ ChannelChat }) => ({
    default: ChannelChat,
  })),
);

/** The bar above the conversation: the sidebar and threads toggles, the bot or channel it belongs to, and the side panel sections. */
export function BotTopBar({
  bot,
  channel,
  rightPanelOpen,
  activeRightPanelTab,
  onToggleSidebar,
}: {
  bot: BotSummary | null;
  channel: ChannelSummary | null;
  rightPanelOpen: boolean;
  activeRightPanelTab: BotPanelTabId | null;
  onToggleSidebar: () => void;
}) {
  const threadsOpen = useBotsStore((state) => state.threadsOpen);
  const toggleThreads = useBotsStore((state) => state.toggleThreads);
  const tabs = visibleBotPanelTabs(bot !== null, channel !== null);

  function toggleSection(id: BotPanelTabId) {
    const panel = useRightPanelStore.getState();
    if (rightPanelOpen && activeRightPanelTab === id) {
      panel.toggle(true);
    } else {
      panel.show(id, true);
    }
  }
  return (
    <div className="flex h-9 shrink-0 items-center gap-2 px-2">
      <TooltipIconButton
        label={copy.sidebar.toggle}
        shortcut={shortcutLabel("toggleSidebar")}
        onClick={onToggleSidebar}
      >
        <SidebarSimpleIcon />
      </TooltipIconButton>
      {bot && (
        <TooltipIconButton
          label={threadsOpen ? copy.bots.threads.hide : copy.bots.threads.show}
          aria-pressed={threadsOpen}
          onClick={toggleThreads}
        >
          <ChatsIcon />
        </TooltipIconButton>
      )}
      {bot && (
        <div className="flex min-w-0 items-center gap-2">
          <BotAvatar name={bot.name} seed={bot.id} color={bot.color} />
          <span className="truncate text-ui">{bot.name}</span>
        </div>
      )}
      {channel && (
        <div className="flex min-w-0 items-center gap-1.5">
          <span aria-hidden="true" className="text-muted-foreground">
            #
          </span>
          <span className="truncate text-ui">{channel.name}</span>
        </div>
      )}
      <div className="ml-auto flex shrink-0 items-center gap-1">
        {tabs.map((tab) => {
          const pressed = rightPanelOpen && activeRightPanelTab === tab.id;
          const TabIcon = tab.icon;
          return (
            <TooltipIconButton
              key={tab.id}
              label={tab.label}
              shortcut={
                tab.id === "bot-details"
                  ? shortcutLabel("toggleFilesPanel")
                  : undefined
              }
              aria-pressed={pressed}
              aria-controls={rightPanelOpen ? "side-panel" : undefined}
              className={cn(pressed && "bg-sidebar-accent text-foreground")}
              onClick={() => toggleSection(tab.id)}
            >
              <TabIcon className="size-4" />
            </TooltipIconButton>
          );
        })}
      </div>
    </div>
  );
}

/** What the main area shows in the Bots view: the picked channel or bot, or a hint to pick one. */
export function BotArea() {
  const bot = useBotsStore(selectedBotOf);
  const channel = useBotsStore(selectedChannelOf);
  const bots = useBotsStore((state) => state.bots);
  if (channel) {
    return (
      <div className="absolute inset-0 bg-background">
        <Suspense fallback={null}>
          <ChannelChat key={channel.id} channel={channel} bots={bots ?? []} />
        </Suspense>
      </div>
    );
  }
  if (!bot) {
    return (
      <div className="absolute inset-0 flex items-center justify-center px-6 text-center text-ui text-muted-foreground">
        {copy.bots.chat.pickBot}
      </div>
    );
  }
  return (
    <div className="absolute inset-0 bg-background">
      <Suspense fallback={null}>
        <BotChat key={bot.id} bot={bot} wideReplies />
      </Suspense>
    </div>
  );
}
