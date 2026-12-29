import { lazy, type ComponentType } from "react";
import {
  BrowsersIcon,
  DesktopTowerIcon,
  HouseIcon,
  RobotIcon,
  TrayIcon,
} from "@phosphor-icons/react";
import type { IconComponent } from "@/components/icons/icon-component";

import { BotsPanel } from "@/bots/BotsPanel";
import { InboxPanel } from "@/inbox/InboxPanel";
import type { NavigationViewId } from "@/navigation/navigation-store";
import { browserHubCopy } from "@/ui-copy/browser-hub";
import { copy } from "@/ui-copy";
import { ProjectsPanel } from "@/workspace/projects/ProjectsPanel";

export interface NavigationView {
  id: NavigationViewId;
  label: string;
  icon: IconComponent;
  /** A view opened from inside another one's panel, so it has no button on the bar. */
  inside?: NavigationViewId;
  /** What the side panel shows while this view is active. Absent for full-screen views. */
  panel?: ComponentType<{ onNavigate?: () => void }>;
}

/** Add a view here and it appears in the primary bar. */
export const NAVIGATION_VIEWS: readonly NavigationView[] = [
  {
    id: "inbox",
    label: copy.inbox.title,
    icon: TrayIcon,
    panel: InboxPanel,
    inside: "projects",
  },
  {
    id: "projects",
    label: copy.navigation.projects,
    icon: HouseIcon,
    panel: ProjectsPanel,
  },
  {
    id: "browsers",
    label: browserHubCopy.browserHub.label,
    icon: BrowsersIcon,
  },
  {
    id: "bots",
    label: copy.navigation.bots,
    icon: RobotIcon,
    panel: BotsPanel,
  },
  {
    id: "remote",
    label: copy.navigation.remote,
    icon: DesktopTowerIcon,
    panel: lazy(() =>
      import("@/remote/RemotePanel").then(({ RemotePanel }) => ({
        default: RemotePanel,
      })),
    ),
  },
];
