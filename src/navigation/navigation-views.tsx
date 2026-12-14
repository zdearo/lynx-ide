import { lazy, type ComponentType } from "react";
import {
  BrowsersIcon,
  DesktopTowerIcon,
  SquaresFourIcon,
  RobotIcon,
} from "@phosphor-icons/react";
import type { IconComponent } from "@/components/icons/icon-component";

import { BotsPanel } from "@/bots/BotsPanel";
import type { NavigationViewId } from "@/navigation/navigation-store";
import { browserHubCopy } from "@/ui-copy/browser-hub";
import { copy } from "@/ui-copy";
import { ProjectsPanel } from "@/workspace/projects/ProjectsPanel";

export interface NavigationView {
  id: NavigationViewId;
  label: string;
  icon: IconComponent;
  /** What the side panel shows while this view is active. Absent for full-screen views. */
  panel?: ComponentType<{ onNavigate?: () => void }>;
}

/** Add a view here and it appears in the primary bar. */
export const NAVIGATION_VIEWS: readonly NavigationView[] = [
  {
    id: "projects",
    label: copy.navigation.projects,
    icon: SquaresFourIcon,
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
