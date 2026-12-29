import { startShellInSelectedWorktree } from "@/terminal/terminal-actions";
import { activeSessionId, useTerminalStore } from "@/terminal/terminal-store";
import { useWorkspaceStore } from "@/workspace/workspace-store";

import { useWorkAreaStore } from "./work-area-store";

/** Shows the worktree's terminal, starting a shell when it has none; hides the area when it is on it. */
export async function toggleTerminal() {
  const worktree = useWorkspaceStore.getState().selectedWorktreePath;
  if (!worktree) return;
  const area = useWorkAreaStore.getState();
  if (area.open && area.active[worktree]?.startsWith("terminal:")) {
    area.setOpen(false);
    return;
  }
  const { sessions, activeByWorktree } = useTerminalStore.getState();
  const id = activeSessionId(sessions, activeByWorktree, worktree);
  if (id) useTerminalStore.getState().setActive(worktree, id);
  else await startShellInSelectedWorktree();
}
