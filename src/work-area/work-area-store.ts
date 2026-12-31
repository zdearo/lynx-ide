import { create } from "zustand";

/** The panels of the work area that are not a file or a terminal. */
export type WorkSection =
  "files" | "changes" | "pull-request" | "notes" | "browser" | "emulator";

export type TabKey =
  `section:${WorkSection}` | `file:${string}` | `terminal:${string}`;

/** The views of the area beside a bot's conversation. */
export type BotTab = "work" | "files" | "connections" | "browser";

/** The conversation's width until the person drags it, and the least it takes. */
export const CHAT_WIDTH = 600;
export const CHAT_MIN_WIDTH = 450;
/** The least the work area takes beside it. */
export const AREA_MIN_WIDTH = 480;

const OPEN_KEY = "lynx.workArea.open";
const WIDTH_KEY = "lynx.workArea.chatWidth";

interface WorkAreaState {
  /** Beside the conversation. Remembered between sessions. */
  open: boolean;
  /** The sections that have a tab, in the order they were opened. */
  sections: WorkSection[];
  /** The tab picked in each worktree. */
  active: Record<string, TabKey>;
  chatWidth: number;
  /** The area's width on screen, so the top strip lines up with it. */
  areaWidth: number | null;
  /** The view picked beside a bot's conversation. */
  botTab: BotTab;
  showBotTab: (tab: BotTab) => void;
  /** The file tree beside an open file. */
  tree: boolean;

  /** Opens the area on a section of `worktree`, giving it a tab. */
  show: (worktree: string, section: WorkSection) => void;
  /** Opens the area on a file or terminal of `worktree`. */
  reveal: (worktree: string, tab: TabKey) => void;
  closeSection: (section: WorkSection) => void;
  setOpen: (open: boolean) => void;
  resize: (chatWidth: number, save: boolean) => void;
  toggleTree: () => void;
}

export const useWorkAreaStore = create<WorkAreaState>((set, get) => ({
  open: read(OPEN_KEY) === "true",
  sections: [],
  active: {},
  chatWidth: Math.max(CHAT_MIN_WIDTH, Number(read(WIDTH_KEY)) || CHAT_WIDTH),
  areaWidth: null,
  tree: true,
  botTab: "work",

  showBotTab(botTab) {
    set({ botTab });
    get().setOpen(true);
  },

  show(worktree, section) {
    set(({ sections, active }) => ({
      sections: sections.includes(section) ? sections : [...sections, section],
      active: { ...active, [worktree]: `section:${section}` },
    }));
    get().setOpen(true);
  },

  reveal(worktree, tab) {
    // Changes shows the diff of the file it picks: it keeps the screen.
    const keeps =
      tab.startsWith("file:") &&
      get().active[worktree] === "section:changes" &&
      get().open;
    if (!keeps)
      set(({ active }) => ({ active: { ...active, [worktree]: tab } }));
    get().setOpen(true);
  },

  closeSection: (section) =>
    set(({ sections }) => ({
      sections: sections.filter((open) => open !== section),
    })),

  setOpen(open) {
    set({ open });
    remember(OPEN_KEY, String(open));
  },

  resize(width, save) {
    const chatWidth = Math.max(CHAT_MIN_WIDTH, Math.round(width));
    set({ chatWidth });
    if (save) remember(WIDTH_KEY, String(chatWidth));
  },

  toggleTree: () => set(({ tree }) => ({ tree: !tree })),
}));

const VIEWS: readonly string[] = [
  "section:files",
  "section:changes",
  "section:pull-request",
  "section:notes",
];

/** What the area shows: a view just for being picked, else the picked tab, else the newest. */
export function shownTab(
  tabs: readonly TabKey[],
  picked: TabKey | undefined,
): TabKey | null {
  if (picked && (VIEWS.includes(picked) || tabs.includes(picked)))
    return picked;
  return tabs.at(-1) ?? null;
}

// localStorage can be blocked; the layout is only a convenience.
function read(key: string): string | null {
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
    // Not remembering is fine.
  }
}
