import { useEffect } from "react";
import { create } from "zustand";

import {
  emulatorApi,
  type EmulatorDevice,
  type EmulatorEventListener,
  type EmulatorLink,
  type EmulatorSession,
} from "@/emulator/emulator-api";
import { errorMessage } from "@/lib/error-message";

const EMPTY_SESSIONS: EmulatorSession[] = [];
const EMPTY_LINKS: EmulatorLink[] = [];

export interface EmulatorDeviceList {
  loading: boolean;
  loaded: boolean;
  devices: EmulatorDevice[];
  error: string | null;
}

const EMPTY_DEVICES: EmulatorDeviceList = {
  loading: false,
  loaded: false,
  devices: [],
  error: null,
};

interface EmulatorStoreState {
  sessions: Record<string, EmulatorSession[]>;
  loaded: Record<string, boolean>;
  sessionsError: Record<string, string | null>;
  links: Record<string, EmulatorLink[]>;
  linksLoaded: Record<string, boolean>;
  devices: Record<string, EmulatorDeviceList>;
  /** The newest session that should be revealed on the map, by worktree. */
  reveal: Record<string, string | null>;
  /** The worktree whose Add emulator dialog is open, or null. */
  addWorktree: string | null;
  openAdd: (worktree: string) => void;
  closeAdd: () => void;

  loadSessions: (worktree: string) => Promise<void>;
  loadDevices: (worktree: string, force?: boolean) => Promise<void>;
  startSession: (
    worktree: string,
    deviceId: string,
  ) => Promise<EmulatorSession>;
  reconnectSession: (sessionId: string) => Promise<void>;
  disconnectSession: (sessionId: string) => Promise<void>;
  resumeSession: (sessionId: string) => Promise<void>;
  stopSession: (sessionId: string) => Promise<void>;
  rotateSession: (sessionId: string) => Promise<void>;
  setSessionVisible: (sessionId: string, visible: boolean) => Promise<void>;
  loadLinks: (worktree: string, force?: boolean) => Promise<void>;
  setLink: (
    worktree: string,
    sessionId: string,
    memberId: string,
    connected: boolean,
  ) => Promise<EmulatorLink[]>;
  clearReveal: (worktree: string, sessionId: string) => void;
  upsertSession: (session: EmulatorSession) => void;
  removeSession: (sessionId: string) => void;
}

function errorText(error: unknown): string {
  return errorMessage(error);
}

function sessionWorktree(
  sessions: Record<string, EmulatorSession[]>,
  sessionId: string,
): string | null {
  for (const [worktree, list] of Object.entries(sessions)) {
    if (list.some((session) => session.id === sessionId)) return worktree;
  }
  return null;
}

function withoutSessionLinks(
  links: Record<string, EmulatorLink[]>,
  sessionId: string,
): Record<string, EmulatorLink[]> {
  let changed = false;
  const next: Record<string, EmulatorLink[]> = {};
  for (const [worktree, list] of Object.entries(links)) {
    const kept = list.filter((link) => link.sessionId !== sessionId);
    if (kept.length !== list.length) changed = true;
    next[worktree] = kept.length === list.length ? list : kept;
  }
  return changed ? next : links;
}

function patchSession(
  sessions: Record<string, EmulatorSession[]>,
  sessionId: string,
  patch: Partial<EmulatorSession>,
): Record<string, EmulatorSession[]> {
  let changed = false;
  const next: Record<string, EmulatorSession[]> = {};
  for (const [worktree, list] of Object.entries(sessions)) {
    if (!list.some((session) => session.id === sessionId)) {
      next[worktree] = list;
      continue;
    }
    next[worktree] = list.map((session) => {
      if (session.id !== sessionId) return session;
      changed = true;
      return { ...session, ...patch };
    });
  }
  return changed ? next : sessions;
}

const sessionLoads = new Map<string, Promise<void>>();
const deviceRequests = new Map<string, number>();
const linkRequests = new Map<string, number>();

let subscribed = false;
let unsubscribeBridge: (() => void) | null = null;

function subscribeBridge(): void {
  if (subscribed) return;
  subscribed = true;
  const listener: EmulatorEventListener = {
    sessionChanged: (session) =>
      useEmulatorStore.getState().upsertSession(session),
    sessionRemoved: (sessionId) =>
      useEmulatorStore.getState().removeSession(sessionId),
    devicesChanged: (worktree) => {
      void useEmulatorStore.getState().loadDevices(worktree, true);
    },
    linksChanged: (worktree) => {
      void useEmulatorStore.getState().loadLinks(worktree, true);
    },
  };
  unsubscribeBridge = emulatorApi.subscribe(listener);
}

export function disposeEmulatorBridge(): void {
  unsubscribeBridge?.();
  unsubscribeBridge = null;
  subscribed = false;
}

export const useEmulatorStore = create<EmulatorStoreState>((set, get) => ({
  sessions: {},
  loaded: {},
  sessionsError: {},
  links: {},
  linksLoaded: {},
  devices: {},
  reveal: {},
  addWorktree: null,

  openAdd(worktree) {
    set({ addWorktree: worktree });
  },

  closeAdd() {
    set({ addWorktree: null });
  },

  async loadSessions(worktree) {
    subscribeBridge();
    if (get().loaded[worktree]) return;
    const pending = sessionLoads.get(worktree);
    if (pending) return pending;
    const task = emulatorApi
      .listSessions(worktree)
      .then((sessions) => {
        set((state) => ({
          sessions: {
            ...state.sessions,
            [worktree]: sessions.filter(
              (session) => session.worktreePath === worktree,
            ),
          },
          loaded: { ...state.loaded, [worktree]: true },
          sessionsError: { ...state.sessionsError, [worktree]: null },
        }));
      })
      .catch((error: unknown) => {
        set((state) => ({
          sessionsError: {
            ...state.sessionsError,
            [worktree]: errorText(error),
          },
        }));
      })
      .finally(() => {
        sessionLoads.delete(worktree);
      });
    sessionLoads.set(worktree, task);
    return task;
  },

  async loadDevices(worktree, force = false) {
    const existing = get().devices[worktree];
    if (existing?.loading) return;
    if (!force && existing?.loaded === true) return;
    const request = (deviceRequests.get(worktree) ?? 0) + 1;
    deviceRequests.set(worktree, request);
    set((state) => ({
      devices: {
        ...state.devices,
        [worktree]: {
          ...(state.devices[worktree] ?? EMPTY_DEVICES),
          loading: true,
          error: null,
        },
      },
    }));
    try {
      const devices = await emulatorApi.listDevices(worktree);
      if (deviceRequests.get(worktree) !== request) return;
      set((state) => ({
        devices: {
          ...state.devices,
          [worktree]: { loading: false, loaded: true, devices, error: null },
        },
      }));
    } catch (error) {
      if (deviceRequests.get(worktree) !== request) return;
      set((state) => ({
        devices: {
          ...state.devices,
          [worktree]: {
            loading: false,
            loaded: false,
            devices: state.devices[worktree]?.devices ?? [],
            error: errorText(error),
          },
        },
      }));
    }
  },

  async startSession(worktree, deviceId) {
    const session = await emulatorApi.startSession({
      worktreePath: worktree,
      deviceId,
    });
    get().upsertSession(session);
    set((state) => ({
      loaded: { ...state.loaded, [worktree]: true },
      reveal: { ...state.reveal, [worktree]: session.id },
    }));
    return session;
  },

  async reconnectSession(sessionId) {
    const worktree = sessionWorktree(get().sessions, sessionId);
    const previous =
      worktree === null
        ? undefined
        : get().sessions[worktree]?.find((session) => session.id === sessionId);
    set((state) => ({
      sessions: patchSession(state.sessions, sessionId, {
        state: "starting",
        error: null,
      }),
    }));
    try {
      const session = await emulatorApi.reconnectSession(sessionId);
      get().upsertSession(session);
    } catch (error) {
      set((state) => ({
        sessions: patchSession(state.sessions, sessionId, {
          state: previous?.state ?? "error",
          error: errorText(error),
        }),
      }));
      throw error;
    }
  },

  async disconnectSession(sessionId) {
    await emulatorApi.disconnectSession(sessionId);
    set((state) => ({
      sessions: patchSession(state.sessions, sessionId, {
        state: "disconnected",
        error: null,
      }),
      links: withoutSessionLinks(state.links, sessionId),
    }));
  },

  async resumeSession(sessionId) {
    await emulatorApi.resumeSession(sessionId);
    set((state) => ({
      sessions: patchSession(state.sessions, sessionId, {
        state: "connected",
        error: null,
      }),
    }));
  },

  async stopSession(sessionId) {
    const worktree = sessionWorktree(get().sessions, sessionId);
    const previous =
      worktree === null
        ? undefined
        : get().sessions[worktree]?.find((session) => session.id === sessionId);
    set((state) => ({
      sessions: patchSession(state.sessions, sessionId, {
        state: "stopping",
      }),
    }));
    try {
      await emulatorApi.stopSession(sessionId);
      get().removeSession(sessionId);
    } catch (error) {
      set((state) => ({
        sessions: patchSession(state.sessions, sessionId, {
          state: previous?.state ?? "error",
          error: errorText(error),
        }),
      }));
      throw error;
    }
  },

  async rotateSession(sessionId) {
    const worktree = sessionWorktree(get().sessions, sessionId);
    if (worktree === null) return;
    const current = get().sessions[worktree]?.find(
      (session) => session.id === sessionId,
    );
    if (!current) return;
    const rotation = ((current.rotation + 90) % 360) as 0 | 90 | 180 | 270;
    await emulatorApi.rotateSession(sessionId, rotation);
    set((state) => ({
      sessions: patchSession(state.sessions, sessionId, { rotation }),
    }));
  },

  async setSessionVisible(sessionId, visible) {
    try {
      await emulatorApi.setSessionVisible(sessionId, visible);
    } catch {
      // Visibility hints are best-effort; the next stream attach retries them.
    }
  },

  async loadLinks(worktree, force = false) {
    subscribeBridge();
    if (!force && get().linksLoaded[worktree]) return;
    const request = (linkRequests.get(worktree) ?? 0) + 1;
    linkRequests.set(worktree, request);
    try {
      const rows = await emulatorApi.listLinks(worktree);
      if (linkRequests.get(worktree) !== request) return;
      set((state) => ({
        links: { ...state.links, [worktree]: rows },
        linksLoaded: { ...state.linksLoaded, [worktree]: true },
      }));
    } catch {
      if (linkRequests.get(worktree) !== request) return;
      set((state) => ({
        linksLoaded: { ...state.linksLoaded, [worktree]: true },
      }));
    }
  },

  async setLink(worktree, sessionId, memberId, connected) {
    subscribeBridge();
    const request = (linkRequests.get(worktree) ?? 0) + 1;
    linkRequests.set(worktree, request);
    const rows = await emulatorApi.setLink(sessionId, memberId, connected);
    if (linkRequests.get(worktree) !== request) return rows;
    set((state) => ({
      links: { ...state.links, [worktree]: rows },
      linksLoaded: { ...state.linksLoaded, [worktree]: true },
    }));
    return rows;
  },

  clearReveal(worktree, sessionId) {
    set((state) => {
      if (state.reveal[worktree] !== sessionId) return state;
      return { reveal: { ...state.reveal, [worktree]: null } };
    });
  },

  upsertSession(session) {
    set((state) => {
      const list = state.sessions[session.worktreePath] ?? [];
      const exists = list.some((item) => item.id === session.id);
      const nextList = exists
        ? list.map((item) => (item.id === session.id ? session : item))
        : [...list, session];
      return {
        sessions: { ...state.sessions, [session.worktreePath]: nextList },
      };
    });
  },

  removeSession(sessionId) {
    set((state) => {
      let changed = false;
      const next: Record<string, EmulatorSession[]> = {};
      for (const [worktree, list] of Object.entries(state.sessions)) {
        if (!list.some((session) => session.id === sessionId)) {
          next[worktree] = list;
          continue;
        }
        changed = true;
        next[worktree] = list.filter((session) => session.id !== sessionId);
      }
      const nextLinks = withoutSessionLinks(state.links, sessionId);
      const linksChanged = nextLinks !== state.links;
      if (!changed && !linksChanged) return state;
      if (!changed) return { links: nextLinks };
      const reveal = Object.fromEntries(
        Object.entries(state.reveal).map(([worktree, id]) => [
          worktree,
          id === sessionId ? null : id,
        ]),
      );
      return linksChanged
        ? { sessions: next, reveal, links: nextLinks }
        : { sessions: next, reveal };
    });
  },
}));

/** The emulator sessions of one worktree, loaded once and kept live by the backend events. */
export function useWorktreeEmulatorSessions(
  worktree: string | null,
): EmulatorSession[] {
  const sessions = useEmulatorStore((state) =>
    worktree === null
      ? EMPTY_SESSIONS
      : (state.sessions[worktree] ?? EMPTY_SESSIONS),
  );
  useEffect(() => {
    if (worktree === null) return;
    subscribeBridge();
    void useEmulatorStore.getState().loadSessions(worktree);
  }, [worktree]);
  return sessions;
}

export function useWorktreeEmulatorLinks(
  worktree: string | null,
): EmulatorLink[] {
  const links = useEmulatorStore((state) =>
    worktree === null ? EMPTY_LINKS : (state.links[worktree] ?? EMPTY_LINKS),
  );
  useEffect(() => {
    if (worktree === null) return;
    subscribeBridge();
    void useEmulatorStore.getState().loadLinks(worktree);
  }, [worktree]);
  return links;
}

export function useEmulatorDevices(
  worktree: string | null,
): EmulatorDeviceList {
  const list = useEmulatorStore((state) =>
    worktree === null
      ? EMPTY_DEVICES
      : (state.devices[worktree] ?? EMPTY_DEVICES),
  );
  return list;
}

export { subscribeBridge as ensureEmulatorBridge };
