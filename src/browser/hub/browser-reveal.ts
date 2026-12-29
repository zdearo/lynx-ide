import { create } from "zustand";

import { commands } from "@/bindings";
import { useBrowserRegistry } from "@/browser/registry/browser-registry-store";
import { useBrowserStore } from "@/browser/browser-store";
import { useEditorStore } from "@/editor/editor-store";
import { WIDE_LAYOUT_QUERY } from "@/hooks/layout-queries";
import { unwrap } from "@/lib/ipc-result";
import { useNavigationStore } from "@/navigation/navigation-store";
import { useWorkAreaStore } from "@/work-area/work-area-store";
import { useWorkspaceStore } from "@/workspace/workspace-store";

interface BrowserRevealState {
  /** The browser the work area shows in each worktree. */
  picked: Record<string, string>;
  pick: (worktreePath: string, instanceId: string) => void;
  reveal: (worktreePath: string, instanceId: string, tabId?: string) => void;
}

function isWideLayout(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia(WIDE_LAYOUT_QUERY).matches
  );
}

/** Opens one browser of a worktree in the work area, returning to Projects through the app's own navigation. */
export const useBrowserReveal = create<BrowserRevealState>((set, get) => ({
  picked: {},

  pick(worktreePath, instanceId) {
    set({ picked: { ...get().picked, [worktreePath]: instanceId } });
  },

  reveal(worktreePath, instanceId, tabId) {
    get().pick(worktreePath, instanceId);
    useWorkspaceStore.getState().selectWorktree(worktreePath);
    useEditorStore.getState().show(worktreePath, null);
    useBrowserStore.getState().setOpen(false);
    useWorkAreaStore.getState().show(worktreePath, "browser");
    const navigation = useNavigationStore.getState();
    const wide = isWideLayout();
    navigation.showProjects(wide, true);
    if (!wide) navigation.setDrawerOpen(false);
    if (tabId === undefined) return;
    const registry = useBrowserRegistry.getState();
    void unwrap(commands.browserTabOpen(tabId, false))
      .then((state) => registry.applyTabState(state))
      .catch((error: unknown) => registry.setFailure(error));
  },
}));
