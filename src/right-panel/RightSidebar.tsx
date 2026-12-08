import {
  selectedBotOf,
  selectedChannelOf,
  useBotsStore,
} from "@/bots/bots-store";
import {
  effectiveBotPanelTab,
  visibleBotPanelTabs,
} from "@/right-panel/bot-panel-tabs";
import { BOT_RIGHT_PANEL_TABS } from "@/right-panel/right-panel-tabs";
import { useRightPanelStore } from "@/right-panel/right-panel-store";

/**
 * The Bots view's side panel content. The section buttons live in the
 * conversation top bar; this renders only the section the top bar picked.
 */
export function RightSidebar() {
  const bot = useBotsStore(selectedBotOf);
  const channel = useBotsStore(selectedChannelOf);
  const activeTab = useRightPanelStore((state) => state.activeTab);

  const visibleIds = new Set<string>(
    visibleBotPanelTabs(bot !== null, channel !== null).map((tab) => tab.id),
  );
  const tabs = BOT_RIGHT_PANEL_TABS.filter((tab) => visibleIds.has(tab.id));
  const tab = effectiveBotPanelTab(tabs, activeTab) ?? tabs[0];
  const Panel = tab.panel;

  return (
    <div className="flex h-full flex-col bg-sidebar text-sidebar-foreground">
      <div className="min-h-0 flex-1">
        <Panel />
      </div>
    </div>
  );
}
