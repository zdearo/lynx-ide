import type { AgentStatusChanged } from "@/bindings";
import { useConfigStore } from "@/config/config-store";
import { agentNotification } from "@/notifications/agent-notification";
import { sendSystemNotice } from "@/notifications/system-notification";
import { currentPresets } from "@/agents/agent-catalog-store";
import { useTerminalStore } from "@/terminal/terminal-store";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import { worktreeLabel } from "@/workspace/worktrees/worktree-label";
import { isAppWindowFocused } from "@/windows/window-focus";
import { ownerOfTerminal } from "@/windows/window-ownership";
import { useWindowStore } from "@/windows/window-store";

/** The repository and branch a worktree path belongs to, as one line. */
function placeOf(worktreePath: string): string {
  const { repos, worktrees } = useWorkspaceStore.getState();
  for (const repo of repos) {
    const worktree = worktrees[repo.id]?.find((w) => w.path === worktreePath);
    if (worktree) return `${repo.name} · ${worktreeLabel(worktree).text}`;
  }
  return worktreePath;
}

/**
 * Tells the user, through the system, that an agent finished or needs them. Call it before the
 * terminal store takes the new status, so the previous one is still there to compare.
 */
export async function notifyAgentStatus(
  change: AgentStatusChanged,
): Promise<void> {
  const session = useTerminalStore
    .getState()
    .sessions.find((candidate) => candidate.id === change.id);
  const config = useConfigStore.getState().snapshot?.config.notifications;
  if (!session || !config) return;
  const window = useWindowStore.getState();
  const workspace = useWorkspaceStore.getState();
  const owner = ownerOfTerminal(
    window.windows,
    {
      repos: workspace.repos,
      folders: workspace.folders,
      worktrees: workspace.worktrees,
    },
    session,
  );
  // Exactly one window tells the system: the one that owns the session.
  if (owner !== window.label) return;

  const preset = currentPresets().find(
    (candidate) => candidate.harness === change.harness,
  );
  const notification = agentNotification({
    previous: session.agentStatus,
    next: change.status,
    config,
    windowActive: isAppWindowFocused(window.label),
    agentName: preset?.label ?? "Agent",
    place: placeOf(session.worktreePath),
  });
  if (!notification) return;

  await sendSystemNotice(notification);
}
