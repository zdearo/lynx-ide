import { create } from "zustand";

/** The sections of the Projects right-hand panel. */
export type WorkspaceSection =
  "files" | "changes" | "pull-request" | "notes" | "browser" | "emulator";
export type RightPanelTabId = WorkspaceSection;
export type ExpandedSection = Extract<
  WorkspaceSection,
  "changes" | "pull-request" | "notes" | "browser" | "emulator"
>;

const DOCKED_OPEN_KEY = "lynx-ide.rightPanelOpen";

interface RightPanelState {
  activeTab: RightPanelTabId;
  workspaceSection: WorkspaceSection | null;
  expandedSection: ExpandedSection | null;
  selectSection: (section: WorkspaceSection | null) => void;
  expandSection: (section: ExpandedSection | null) => void;
  /** Wide window: the panel sits beside the terminal. Remembered between sessions. */
  dockedOpen: boolean;
  /** Narrower window: the panel slides over the terminal. Always starts closed. */
  drawerOpen: boolean;

  selectTab: (tab: RightPanelTabId) => void;
  toggle: (canDock: boolean) => void;
  /** Opens the panel on `tab`, whichever way it is shown. */
  show: (tab: RightPanelTabId, canDock: boolean) => void;
  /** Opens the docked panel and keeps its tab: picking a member or a note on the map shows its sheet. */
  openDocked: () => void;
  setDrawerOpen: (open: boolean) => void;
}

export const useRightPanelStore = create<RightPanelState>((set, get) => ({
  activeTab: "files",
  workspaceSection: null,
  expandedSection: null,
  selectSection: (workspaceSection) => set({ workspaceSection }),
  expandSection: (expandedSection) => set({ expandedSection }),
  dockedOpen: readOpen(),
  drawerOpen: false,

  selectTab: (activeTab) => set({ activeTab }),

  toggle(canDock) {
    if (canDock) {
      set((state) => ({ dockedOpen: !state.dockedOpen }));
      remember(get().dockedOpen);
    } else {
      set((state) => ({ drawerOpen: !state.drawerOpen }));
    }
  },

  openDocked: () => {
    set({ dockedOpen: true });
    remember(true);
  },

  show(tab, canDock) {
    if (canDock) {
      set({
        activeTab: tab,
        dockedOpen: true,
        workspaceSection: tab,
      });
      remember(true);
    } else {
      set({ activeTab: tab, drawerOpen: true });
    }
  },

  setDrawerOpen: (drawerOpen) => set({ drawerOpen }),
}));

// localStorage can be blocked; whether the panel was open is only a convenience.
function readOpen(): boolean {
  try {
    return localStorage.getItem(DOCKED_OPEN_KEY) === "true";
  } catch {
    return false;
  }
}

function remember(open: boolean) {
  try {
    localStorage.setItem(DOCKED_OPEN_KEY, String(open));
  } catch {
    // Not remembering is fine.
  }
}
