import { GlobeIcon, InfoIcon, TerminalIcon } from "@phosphor-icons/react";

import type { IconComponent } from "@/components/icons/icon-component";
import type { RightPanelTabId } from "@/right-panel/right-panel-store";
import { copy } from "@/ui-copy";

/** The Bots-view sections that the conversation bar can show. */
export type BotPanelTabId = Extract<
  RightPanelTabId,
  "bot-details" | "bot-agents" | "bot-browser"
>;

/**
 * A bot section's label and icon only. This stays separate from
 * `BOT_RIGHT_PANEL_TABS`, whose panel components are heavy and should load with
 * the side panel, not with the always-mounted conversation bar.
 */
export interface BotPanelTabMeta {
  id: BotPanelTabId;
  label: string;
  icon: IconComponent;
}

export const BOT_PANEL_TAB_META: readonly BotPanelTabMeta[] = [
  {
    id: "bot-details",
    label: copy.bots.details.tab,
    icon: InfoIcon,
  },
  {
    id: "bot-agents",
    label: copy.bots.agents.tab,
    icon: TerminalIcon,
  },
  {
    id: "bot-browser",
    label: copy.bots.browser.tab,
    icon: GlobeIcon,
  },
];

/**
 * The section buttons that make sense for the current Bots-view pick. A bot
 * has all three; a channel only has details (it renders `ChannelDetails`);
 * with nothing picked, details remains the fallback that explains the pick.
 */
export function visibleBotPanelTabs(
  hasBot: boolean,
  hasChannel: boolean,
): readonly BotPanelTabMeta[] {
  if (!hasBot || hasChannel) {
    return BOT_PANEL_TAB_META.filter((tab) => tab.id === "bot-details");
  }
  return BOT_PANEL_TAB_META;
}

/** The visible tab to show for a remembered tab id, falling back to the first visible one. */
export function effectiveBotPanelTab<T extends { id: string }>(
  tabs: readonly T[],
  activeTab: string,
): T | undefined {
  return tabs.find((tab) => tab.id === activeTab) ?? tabs[0];
}
