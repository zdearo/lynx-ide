import {
  BrowsersIcon,
  DeviceMobileIcon,
  GitDiffIcon,
  GitPullRequestIcon,
  NoteIcon,
  TreeViewIcon,
} from "@phosphor-icons/react";

import type { IconComponent } from "@/components/icons/icon-component";
import { copy } from "@/ui-copy";

import type { WorkSection } from "./work-area-store";

interface Section {
  id: WorkSection;
  label: string;
  icon: IconComponent;
}

/** One of each per worktree, always reachable. */
export const VIEW_SECTIONS: readonly Section[] = [
  { id: "files", label: copy.files.title, icon: TreeViewIcon },
  { id: "changes", label: copy.changes.title, icon: GitDiffIcon },
  { id: "pull-request", label: copy.pullRequest.tab, icon: GitPullRequestIcon },
  { id: "notes", label: copy.team.note.tab, icon: NoteIcon },
];

/** Opened and closed like a terminal or a file: each takes a tab. */
export const ITEM_SECTIONS: readonly Section[] = [
  { id: "browser", label: copy.rightPanel.browser.tab, icon: BrowsersIcon },
  {
    id: "emulator",
    label: copy.rightPanel.emulator.tab,
    icon: DeviceMobileIcon,
  },
];
