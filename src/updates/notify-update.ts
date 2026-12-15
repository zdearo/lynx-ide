import { toast } from "sonner";

import type { UpdateStatus } from "@/bindings";
import { useConfigStore } from "@/config/config-store";
import { useNavigationStore } from "@/navigation/navigation-store";
import { sendSystemNotice } from "@/notifications/system-notification";
import { updateAnnouncement } from "@/updates/update-notification";
import { copy } from "@/ui-copy";
import { isAppWindowFocused } from "@/windows/window-focus";
import { isMainWindowLabel } from "@/windows/window-identity";
import { useWindowStore } from "@/windows/window-store";

/** The version announced in this session, so the same release is not announced twice. */
let announced: string | null = null;

/**
 * Tells the user a new version is out: a notice in the app that stays until it is dismissed, and
 * a system notification when that kind is on and the window is not in front.
 */
export function notifyUpdate(status: UpdateStatus): void {
  const config = useConfigStore.getState().snapshot?.config.notifications;
  if (!config) return;
  const label = useWindowStore.getState().label;
  // The main window announces an update once, even with other windows open.
  if (!isMainWindowLabel(label)) return;

  const announcement = updateAnnouncement({
    status,
    announced,
    config,
    windowActive: isAppWindowFocused(label),
  });
  if (!announcement) return;

  announced = announcement.version;
  toast(copy.notifications.updateAvailable(announcement.version), {
    description: copy.notifications.updateBody,
    duration: Number.POSITIVE_INFINITY,
    action: {
      label: copy.notifications.updateView,
      onClick: () => useNavigationStore.getState().openSettings("updates"),
    },
  });
  if (announcement.system) void sendSystemNotice(announcement.system);
}
