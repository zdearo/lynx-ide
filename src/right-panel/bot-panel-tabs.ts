import {
  ActivityIcon,
  ChatsIcon,
  GearIcon,
  GlobeIcon,
} from "@phosphor-icons/react";

import type { IconComponent } from "@/components/icons/icon-component";
import type { RightPanelTabId } from "@/right-panel/right-panel-store";
import { copy } from "@/ui-copy";

/** The Bots-view sections that the conversation bar can show. */
export type BotPanelTabId = Extract<
  RightPanelTabId,
  "bot-details" | "bot-agents" | "bot-conversations" | "bot-browser"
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
    id: "bot-agents",
    label: copy.bots.activity.tab,
    icon: ActivityIcon,
  },
  {
    id: "bot-conversations",
    label: copy.bots.activity.conversations,
    icon: ChatsIcon,
  },
  {
    id: "bot-details",
    label: copy.bots.activity.configuration,
    icon: GearIcon,
  },
  {
    id: "bot-browser",
    label: copy.bots.browser.tab,
    icon: GlobeIcon,
  },
];

/**
 * The section buttons that make sense for the current Bots-view pick. A bot
 * has all sections; channels share work activity and expose their own configuration;
 * with nothing picked, details remains the fallback that explains the pick.
 */
export function visibleBotPanelTabs(
  hasBot: boolean,
  hasChannel: boolean,
): readonly BotPanelTabMeta[] {
  if (hasChannel) {
    return BOT_PANEL_TAB_META.filter(
      (tab) => tab.id === "bot-details" || tab.id === "bot-agents",
    );
  }
  if (!hasBot)
    return BOT_PANEL_TAB_META.filter((tab) => tab.id === "bot-details");
  return BOT_PANEL_TAB_META;
}

/** The visible tab to show for a remembered tab id, falling back to the first visible one. */
export function effectiveBotPanelTab<T extends { id: string }>(
  tabs: readonly T[],
  activeTab: string,
): T | undefined {
  return tabs.find((tab) => tab.id === activeTab) ?? tabs[0];
}
