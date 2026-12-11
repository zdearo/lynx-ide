import { create } from "zustand";

export const BOT_CHAT_MIN_WIDTH = 500;
export const BOT_INSPECTOR_MIN_WIDTH = 272;
export const BOT_INSPECTOR_MAX_WIDTH = 440;
export const BOT_INSPECTOR_DEFAULT_WIDTH = 328;
const OPEN_KEY = "lynx.bots.inspectorOpen";
const LEGACY_OPEN_KEY = "lynx.bots.threadsOpen";
const WIDTH_KEY = "lynx.bots.inspectorWidth";

export function botInspectorGeometry(
  workspaceWidth: number,
  preferred: number,
) {
  const max = Math.min(
    BOT_INSPECTOR_MAX_WIDTH,
    workspaceWidth - BOT_CHAT_MIN_WIDTH,
  );
  return {
    docked: max >= BOT_INSPECTOR_MIN_WIDTH,
    max: Math.max(BOT_INSPECTOR_MIN_WIDTH, max),
    width: Math.max(BOT_INSPECTOR_MIN_WIDTH, Math.min(max, preferred)),
  };
}

function stored(key: string) {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function remember(key: string, value: string) {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Preferences do not affect the conversation.
  }
}

/** The inspector starts as the old threads column was left, inheriting it once. */
function pinnedAtStart() {
  const current = stored(OPEN_KEY);
  if (current !== null) return current === "true";
  const legacy = stored(LEGACY_OPEN_KEY);
  if (legacy === null) return false;
  remember(OPEN_KEY, legacy);
  return legacy === "true";
}

const widthAtStart = Number(stored(WIDTH_KEY));
type InspectorState = {
  workspaceWidth: number;
  preferredWidth: number;
  pinned: boolean;
  drawer: boolean;
  measure: (width: number) => void;
  toggle: () => void;
  closeDrawer: () => void;
  resize: (width: number, persist: boolean) => void;
};

export const useBotInspector = create<InspectorState>((set, get) => ({
  workspaceWidth: 0,
  preferredWidth:
    widthAtStart >= BOT_INSPECTOR_MIN_WIDTH &&
    widthAtStart <= BOT_INSPECTOR_MAX_WIDTH
      ? widthAtStart
      : BOT_INSPECTOR_DEFAULT_WIDTH,
  pinned: pinnedAtStart(),
  drawer: false,
  measure(workspaceWidth) {
    const { workspaceWidth: previous, preferredWidth } = get();
    if (workspaceWidth === previous || workspaceWidth === 0) return;
    const docked = botInspectorGeometry(workspaceWidth, preferredWidth).docked;
    set({ workspaceWidth, ...(docked ? { drawer: false } : {}) });
  },
  toggle() {
    const { workspaceWidth, preferredWidth, pinned, drawer } = get();
    if (botInspectorGeometry(workspaceWidth, preferredWidth).docked) {
      set({ pinned: !pinned });
      remember(OPEN_KEY, String(!pinned));
    } else {
      set({ drawer: !drawer });
    }
  },
  closeDrawer: () => set({ drawer: false }),
  resize(width, persist) {
    const next = Math.round(
      Math.max(
        BOT_INSPECTOR_MIN_WIDTH,
        Math.min(BOT_INSPECTOR_MAX_WIDTH, width),
      ),
    );
    set({ preferredWidth: next });
    if (persist) remember(WIDTH_KEY, String(next));
  },
}));
