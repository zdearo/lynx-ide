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

export const WORK_SECTIONS: readonly {
  id: WorkSection;
  label: string;
  icon: IconComponent;
}[] = [
  { id: "files", label: copy.files.title, icon: TreeViewIcon },
  { id: "changes", label: copy.changes.title, icon: GitDiffIcon },
  { id: "pull-request", label: copy.pullRequest.tab, icon: GitPullRequestIcon },
  { id: "notes", label: copy.team.note.tab, icon: NoteIcon },
  { id: "browser", label: copy.rightPanel.browser.tab, icon: BrowsersIcon },
  {
    id: "emulator",
    label: copy.rightPanel.emulator.tab,
    icon: DeviceMobileIcon,
  },
];
