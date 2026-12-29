import { create } from "zustand";
import { toast } from "sonner";

import {
  commands,
  events,
  type AgentStatus,
  type HarnessId,
  type TerminalInfo,
} from "@/bindings";
import { unwrap } from "@/lib/ipc-result";
import { errorMessage } from "@/lib/error-message";
import { isSshWorktreeKey } from "@/remote/worktree-key";
import { useWorkAreaStore } from "@/work-area/work-area-store";
import { copy } from "@/ui-copy";

// The real size is sent as soon as the view fits itself.
const INITIAL_COLS = 120;
const INITIAL_ROWS = 32;

interface TerminalState {
  sessions: TerminalInfo[];
  activeByWorktree: Record<string, string>;
  /** Asks a view to take keyboard focus, even when its tab was already the active one. */
  focusRequest: { id: string; nonce: number } | null;

  load: () => Promise<void>;
  /** Starts a terminal. With `memberId` it is that member's session; without it the team gets a member for it. */
  create: (
    worktreePath: string,
    command: string | null,
    memberId?: string,
  ) => Promise<TerminalInfo>;
  close: (id: string) => Promise<void>;
  /** The backend closed a session on its own: its tab goes as on a close, without asking the backend again. */
  dropClosed: (id: string) => void;
  closeAllIn: (worktreePath: string) => Promise<void>;
  setActive: (worktreePath: string, id: string) => void;
  requestFocus: (id: string) => void;
  markExited: (
    id: string,
    exitCode: number | null,
    reconnectable?: boolean,
  ) => void;
  /** A session became an agent, stopped being one, or its agent changed status. */
  setAgentState: (
    id: string,
    harness: HarnessId | null,
    status: AgentStatus | null,
  ) => void;
  markSeen: (id: string) => void;
  /** A session was started by the backend, possibly for an agent: listed, not made active. */
  added: (session: TerminalInfo) => void;
  /** Freezes a terminal the user is not using. The backend refuses, with the reason, when it cannot. */
  hibernate: (id: string) => Promise<void>;
  /** The terminal got input, so the daemon has run it again. */
  woken: (id: string) => void;
  /** Starts a session that was open when the app quit, under the same id. */
  restore: (id: string) => Promise<void>;
  /** The agent named its conversation: the tab takes the name. */
  setTitle: (id: string, title: string) => void;
}

// The title events are listened to once, when the sessions first load.
let listeningTitles = false;
// An attach can lose SSH so quickly its exit event arrives before restore's
// IPC response. An older "running" response must not overwrite that exit.
const restoring = new Map<
  string,
  { exitCode: number | null; reconnectable: boolean } | null
>();

/** The list and the active tabs without one session. When it was the active tab, the tab next to it takes over. */
function withoutSession(
  state: Pick<TerminalState, "sessions" | "activeByWorktree">,
  id: string,
): Pick<TerminalState, "sessions" | "activeByWorktree"> {
  const worktreePath = state.sessions.find((s) => s.id === id)?.worktreePath;
  if (worktreePath === undefined) return state;
  const siblings = state.sessions.filter(
    (s) => s.worktreePath === worktreePath,
  );
  const index = siblings.findIndex((s) => s.id === id);
  const neighbor = siblings[index - 1] ?? siblings[index + 1];
  const activeByWorktree = { ...state.activeByWorktree };
  if (activeByWorktree[worktreePath] === id) {
    if (neighbor) activeByWorktree[worktreePath] = neighbor.id;
    else delete activeByWorktree[worktreePath];
  }
  return {
    sessions: state.sessions.filter((s) => s.id !== id),
    activeByWorktree,
  };
}

/** The list with the session at its end, unless it is already listed: the screen hears of its own
 * new sessions twice, from the event and from the command's answer. */
function withSession(sessions: TerminalInfo[], session: TerminalInfo) {
  return sessions.some((s) => s.id === session.id)
    ? sessions
    : [...sessions, session];
}

export const useTerminalStore = create<TerminalState>((set, get) => ({
  sessions: [],
  activeByWorktree: {},
  focusRequest: null,

  /** Sessions outlive a webview reload, so the list comes from the backend. */
  async load() {
    if (!listeningTitles) {
      listeningTitles = true;
      void events.terminalTitleChanged.listen(({ payload }) =>
        get().setTitle(payload.id, payload.title),
      );
    }
    set({ sessions: await unwrap(commands.listTerminals()) });
  },

  async create(worktreePath, command, memberId) {
    const session = await unwrap(
      commands.createTerminal(
        worktreePath,
        command,
        INITIAL_COLS,
        INITIAL_ROWS,
        memberId ?? null,
      ),
    );
    set((state) => ({
      sessions: withSession(state.sessions, session),
      activeByWorktree: {
        ...state.activeByWorktree,
        [worktreePath]: session.id,
      },
    }));
    useWorkAreaStore.getState().reveal(worktreePath, `terminal:${session.id}`);
    return session;
  },

  added(session) {
    set((state) => ({ sessions: withSession(state.sessions, session) }));
  },

  async close(id) {
    const session = get().sessions.find((candidate) => candidate.id === id);
    if (!session) return;

    if (isSshWorktreeKey(session.worktreePath)) {
      // Closing is not just a local UI update: the host must confirm that
      // remote session ended. Keep the card and its Reconnect action on SSH failure.
      try {
        await unwrap(commands.closeTerminal(id));
      } catch (error) {
        toast.error(copy.terminal.closeFailed, {
          description: errorMessage(error),
        });
        return;
      }
      set((state) => withoutSession(state, id));
    } else {
      set((state) => withoutSession(state, id));
      await commands.closeTerminal(id);
    }
  },

  dropClosed(id) {
    if (!get().sessions.some((s) => s.id === id)) return;
    set((state) => withoutSession(state, id));
  },

  async closeAllIn(worktreePath) {
    const ids = get()
      .sessions.filter((s) => s.worktreePath === worktreePath)
      .map((s) => s.id);
    await Promise.all(ids.map((id) => get().close(id)));
  },

  setActive(worktreePath, id) {
    set((state) => ({
      activeByWorktree: { ...state.activeByWorktree, [worktreePath]: id },
    }));
    useWorkAreaStore.getState().reveal(worktreePath, `terminal:${id}`);
  },

  requestFocus(id) {
    set((state) => ({
      focusRequest: { id, nonce: (state.focusRequest?.nonce ?? 0) + 1 },
    }));
  },

  markExited(id, exitCode, reconnectable = false) {
    if (restoring.has(id)) restoring.set(id, { exitCode, reconnectable });
    set((state) => ({
      sessions: state.sessions.map((s) =>
        s.id === id
          ? {
              ...s,
              running: false,
              exitCode,
              agentStatus: null,
              restorable: reconnectable,
            }
          : s,
      ),
    }));
  },

  setAgentState(id, harness, status) {
    set((state) => ({
      sessions: state.sessions.map((s) =>
        s.id === id ? { ...s, harness, agentStatus: status } : s,
      ),
    }));
  },

  async hibernate(id) {
    await unwrap(commands.hibernateTerminal(id));
    set((state) => ({
      sessions: state.sessions.map((s) =>
        s.id === id ? { ...s, hibernated: true } : s,
      ),
    }));
  },

  woken(id) {
    // Returns the same state when nothing changes, so typing does not redraw the tabs.
    set((state) =>
      state.sessions.some((s) => s.id === id && s.hibernated)
        ? {
            sessions: state.sessions.map((s) =>
              s.id === id ? { ...s, hibernated: false } : s,
            ),
          }
        : state,
    );
  },

  markSeen(id) {
    // The backend clears "done" and reports it back as a status change, so the store waits for that.
    void commands.markAgentSeen(id);
  },

  async restore(id) {
    if (restoring.has(id)) return;
    restoring.set(id, null);
    try {
      const session = await unwrap(commands.restoreTerminal(id));
      const ended = restoring.get(id);
      const visible = ended
        ? {
            ...session,
            running: false,
            exitCode: ended.exitCode,
            agentStatus: null,
            restorable: ended.reconnectable,
          }
        : session;
      set((state) => ({
        sessions: state.sessions.map((s) => (s.id === id ? visible : s)),
      }));
    } finally {
      restoring.delete(id);
    }
  },

  setTitle(id, title) {
    // Returns the same state when the title is unchanged, so the tabs do not redraw.
    set((state) =>
      state.sessions.some((s) => s.id === id && s.title !== title)
        ? {
            sessions: state.sessions.map((s) =>
              s.id === id ? { ...s, title } : s,
            ),
          }
        : state,
    );
  },
}));

/** The tab that is showing for a worktree: the remembered one, else the newest. */
export function activeSessionId(
  sessions: readonly TerminalInfo[],
  activeByWorktree: Record<string, string>,
  worktreePath: string | null,
): string | null {
  if (!worktreePath) return null;
  const own = sessions.filter((s) => s.worktreePath === worktreePath);
  const remembered = activeByWorktree[worktreePath];
  if (remembered && own.some((s) => s.id === remembered)) return remembered;
  return own.at(-1)?.id ?? null;
}
