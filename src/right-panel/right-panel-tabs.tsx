import type { ComponentType } from "react";
import { BrowserTabPanel } from "@/browser/BrowserTabPanel";
import {
  BotActivityPanel,
  BotConversationsPanel,
} from "@/bots/activity/BotActivityPanel";
import { BotBrowserPanel } from "@/bots/BotBrowserPanel";
import { BotDetailsPanel } from "@/bots/BotDetailsPanel";
import { ChangesPanel } from "@/changes/ChangesPanel";
import {
  GitDiffIcon,
  GitPullRequestIcon,
  GlobeIcon,
  NoteIcon,
  TreeViewIcon,
} from "@phosphor-icons/react";
import type { IconComponent } from "@/components/icons/icon-component";

import { FilesPanel } from "@/files/FilesPanel";
import { PullRequestPanel } from "@/pull-request/PullRequestPanel";
import {
  BOT_PANEL_TAB_META,
  type BotPanelTabId,
} from "@/right-panel/bot-panel-tabs";
import type {
  RightPanelTabId,
  WorkspaceSection,
} from "@/right-panel/right-panel-store";
import { WorkspaceNotes } from "@/right-panel/WorkspaceNotes";
import { copy } from "@/ui-copy";

export interface RightPanelTab<T extends RightPanelTabId = RightPanelTabId> {
  id: T;
  label: string;
  icon: IconComponent;
  panel: ComponentType;
  /** Draws a thin divider before this tab, to set off a group of tabs. */
  separatorBefore?: boolean;
}

/** Add a tab here and it appears in the side panel's tab bar. */
export const RIGHT_PANEL_TABS: readonly RightPanelTab<WorkspaceSection>[] = [
  {
    id: "files",
    label: copy.files.title,
    icon: TreeViewIcon,
    panel: FilesPanel,
  },
  {
    id: "changes",
    label: copy.changes.title,
    icon: GitDiffIcon,
    panel: ChangesPanel,
  },
  {
    id: "pull-request",
    label: copy.pullRequest.tab,
    icon: GitPullRequestIcon,
    panel: PullRequestPanel,
  },
  {
    id: "browser",
    label: copy.browser.tab,
    icon: GlobeIcon,
    panel: BrowserTabPanel,
    separatorBefore: true,
  },
  {
    id: "notes",
    label: copy.team.note.tab,
    icon: NoteIcon,
    panel: WorkspaceNotes,
  },
];

const BOT_PANELS: Record<BotPanelTabId, ComponentType> = {
  "bot-details": BotDetailsPanel,
  "bot-agents": BotActivityPanel,
  "bot-conversations": BotConversationsPanel,
  "bot-browser": BotBrowserPanel,
};

/** The side panel while the Bots view is open: what the picked bot is set up to do, and its browser. */
export const BOT_RIGHT_PANEL_TABS: readonly RightPanelTab[] =
  BOT_PANEL_TAB_META.map((tab) => ({
    ...tab,
    panel: BOT_PANELS[tab.id],
  }));
