import { useConfigStore } from "@/config/config-store";
import { agentNotification } from "@/notifications/agent-notification";
import { sendSystemNotice } from "@/notifications/system-notification";
import { isAppWindowFocused } from "@/windows/window-focus";
import { useWindowStore } from "@/windows/window-store";

export type Attention = "needsYou" | "done";

/**
 * Tells the system a conversation finished or needs the person. Returns whether it is in front of
 * them already, so there is nothing left unseen.
 */
export function announce(
  agentName: string,
  place: string,
  next: Attention,
  onScreen: boolean,
): boolean {
  const { label } = useWindowStore.getState();
  const focused = isAppWindowFocused(label);
  const config = useConfigStore.getState().snapshot?.config.notifications;
  // Every window hears the events; one tells the system.
  if (config && label === "main") {
    const notification = agentNotification({
      previous: null,
      next,
      config,
      windowActive: focused,
      agentName,
      place,
    });
    if (notification) void sendSystemNotice(notification);
  }
  return focused && onScreen;
}
