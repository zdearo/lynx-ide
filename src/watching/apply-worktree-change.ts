import type { WorktreeChanged } from "@/bindings";
import { useExplorerStore } from "@/files/explorer-store";
import { directoriesToReload } from "@/watching/worktree-change";

/** Lists again the explorer folders that a burst of file changes made out of date. */
export function applyWorktreeChange(change: WorktreeChanged): void {
  const { worktreePath } = change;

  const explorer = useExplorerStore.getState();
  for (const directory of directoriesToReload(
    explorer.trees[worktreePath],
    change,
  )) {
    void explorer.load(worktreePath, directory);
  }
}
