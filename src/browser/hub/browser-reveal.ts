import { create } from "zustand";

import { useBrowserStore } from "@/browser/browser-store";
import { useEditorStore } from "@/editor/editor-store";
import { WIDE_LAYOUT_QUERY } from "@/hooks/layout-queries";
import { useNavigationStore } from "@/navigation/navigation-store";
import { useRightPanelStore } from "@/right-panel/right-panel-store";
import { useWorkspaceStore } from "@/workspace/workspace-store";

export interface BrowserRevealPending {
  worktreePath: string;
  instanceId: string;
  tabId?: string;
}

interface BrowserRevealState {
  /** Set by the gallery; the canvas consumes it when the worktree and its node are ready. */
  pending: BrowserRevealPending | null;
  reveal: (worktreePath: string, instanceId: string, tabId?: string) => void;
  clear: (instanceId: string) => void;
}

function isWideLayout(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia(WIDE_LAYOUT_QUERY).matches
  );
}

/**
 * Asks the canvas for one browser instance on a worktree. Revealing selects the
 * worktree and returns to Projects through the app's own navigation.
 */
export const useBrowserReveal = create<BrowserRevealState>((set, get) => ({
  pending: null,

  reveal(worktreePath, instanceId, tabId) {
    set({
      pending:
        tabId === undefined
          ? { worktreePath, instanceId }
          : { worktreePath, instanceId, tabId },
    });
    useWorkspaceStore.getState().selectWorktree(worktreePath);
    useEditorStore.getState().show(worktreePath, null);
    useBrowserStore.getState().setOpen(false);
    useRightPanelStore.getState().expandSection(null);
    const navigation = useNavigationStore.getState();
    const wide = isWideLayout();
    navigation.showProjects(wide, true);
    if (!wide) navigation.setDrawerOpen(false);
  },

  clear(instanceId) {
    const pending = get().pending;
    if (pending !== null && pending.instanceId === instanceId) {
      set({ pending: null });
    }
  },
}));
