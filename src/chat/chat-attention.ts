import type { HarnessId } from "@/bindings";
import { useConfigStore } from "@/config/config-store";
import { agentNotification } from "@/notifications/agent-notification";
import { sendSystemNotice } from "@/notifications/system-notification";
import { copy } from "@/ui-copy";
import { isAppWindowFocused } from "@/windows/window-focus";
import { useWindowStore } from "@/windows/window-store";
import { useWorkspaceStore } from "@/workspace/workspace-store";

export type Attention = "needsYou" | "done";

/**
 * Tells the system a conversation finished or needs the person. Returns whether it is in front of
 * them already, so there is nothing left unseen.
 */
export function announce(
  chat: { worktree: string },
  agent: HarnessId,
  next: Attention,
  at: { current: boolean },
): boolean {
  const { label } = useWindowStore.getState();
  const focused = isAppWindowFocused(label);
  const selected =
    useWorkspaceStore.getState().selectedWorktreePath === chat.worktree;
  const config = useConfigStore.getState().snapshot?.config.notifications;
  // Every window hears the events; one tells the system.
  if (config && label === "main") {
    const notification = agentNotification({
      previous: null,
      next,
      config,
      windowActive: focused,
      agentName: copy.chat.agents[agent as keyof typeof copy.chat.agents],
      place: chat.worktree.split(/[/\\]/).pop() ?? chat.worktree,
    });
    if (notification) void sendSystemNotice(notification);
  }
  return focused && selected && at.current;
}
