import { useEffect } from "react";
import { create } from "zustand";

import {
  commands,
  events,
  type BrowserInstanceInfo,
  type BrowserRegistrySnapshot,
  type BrowserTabInfo,
  type BrowserTabState,
  type IpcErrorKind,
  type PageOwner,
} from "@/bindings";
import { normalizeBrowserAddress } from "@/browser/registry/browser-registry-address";
import { errorMessage } from "@/lib/error-message";
import { IpcRequestError, unwrap } from "@/lib/ipc-result";
import { browserRegistryCopy } from "@/ui-copy/browser-registry";

const copy = browserRegistryCopy.browserRegistry;

export interface BrowserRegistryFailure {
  message: string;
  kind: IpcErrorKind | null;
}

export interface BrowserAgentAction {
  agent: string;
  summary: string;
}

export interface BrowserRegistryState {
  instances: BrowserInstanceInfo[];
  states: Record<string, BrowserTabState>;
  loading: boolean;
  error: string | null;
  errorKind: IpcErrorKind | null;
  agentActions: Record<number, BrowserAgentAction>;
  noteAgentActivity: (page: number, agent: string, summary: string) => void;
  releaseAgentActivity: () => void;
  createInstance: (
    owner: PageOwner,
    title?: string,
    profileId?: string,
    url?: string,
  ) => Promise<BrowserInstanceInfo | null>;
  openInstance: (instanceId: string) => Promise<void>;
  renameInstance: (instanceId: string, title: string) => Promise<void>;
  duplicateInstance: (
    instanceId: string,
  ) => Promise<BrowserInstanceInfo | null>;
  closeInstance: (instanceId: string) => Promise<void>;
  loadSnapshot: () => Promise<void>;
  applySnapshot: (snapshot: BrowserRegistrySnapshot) => void;
  applyInstances: (instances: BrowserInstanceInfo[]) => void;
  applyInstance: (instance: BrowserInstanceInfo) => void;
  applyTabCreated: (tab: BrowserTabInfo) => void;
  applyTabState: (state: BrowserTabState) => void;
  setFailure: (error: unknown) => void;
  clearError: () => void;
}

function failureOf(error: unknown): BrowserRegistryFailure {
  return {
    kind: error instanceof IpcRequestError ? error.kind : null,
    message: errorMessage(error),
  };
}

function indexTabStates(
  tabs: readonly BrowserTabState[],
): Record<string, BrowserTabState> {
  const states: Record<string, BrowserTabState> = {};
  for (const state of tabs) states[state.tabId] = state;
  return states;
}

function pruneTabStates(
  states: Record<string, BrowserTabState>,
  instances: readonly BrowserInstanceInfo[],
): Record<string, BrowserTabState> {
  const live = new Set<string>();
  for (const instance of instances) {
    for (const tab of instance.tabs) live.add(tab.id);
  }
  let changed = false;
  const next: Record<string, BrowserTabState> = {};
  for (const [tabId, state] of Object.entries(states)) {
    if (live.has(tabId)) next[tabId] = state;
    else changed = true;
  }
  return changed ? next : states;
}

function upsertInstance(
  instances: readonly BrowserInstanceInfo[],
  instance: BrowserInstanceInfo,
): BrowserInstanceInfo[] {
  const index = instances.findIndex((entry) => entry.id === instance.id);
  if (index === -1) return [...instances, instance];
  const next = [...instances];
  next[index] = instance;
  return next;
}

function selectedTabOf(
  instance: BrowserInstanceInfo,
): BrowserInstanceInfo["tabs"][number] | null {
  const tabs = [...instance.tabs].sort(
    (a, b) => a.position - b.position || a.id.localeCompare(b.id),
  );
  if (instance.selectedTabId !== null) {
    const selected = tabs.find((tab) => tab.id === instance.selectedTabId);
    if (selected) return selected;
  }
  return tabs.find((tab) => tab.selected) ?? tabs[0] ?? null;
}

function optionalAddress(url: string | undefined): string | null {
  if (url === undefined) return null;
  const trimmed = url.trim();
  if (trimmed === "") return null;
  return normalizeBrowserAddress(trimmed);
}

const AGENT_ACTION_MS = 40_000;
const agentActionTimers = new Map<number, ReturnType<typeof setTimeout>>();
const openRequests = new Map<string, number>();

function instanceHasTab(
  instances: readonly BrowserInstanceInfo[],
  instanceId: string,
  tabId: string,
): boolean {
  return (
    instances
      .find((entry) => entry.id === instanceId)
      ?.tabs.some((entry) => entry.id === tabId) ?? false
  );
}

export const useBrowserRegistry = create<BrowserRegistryState>((set, get) => ({
  instances: [],
  states: {},
  loading: true,
  error: null,
  errorKind: null,
  agentActions: {},

  noteAgentActivity: (page, agent, summary) => {
    const previous = agentActionTimers.get(page);
    if (previous !== undefined) clearTimeout(previous);
    const timer = setTimeout(() => {
      agentActionTimers.delete(page);
      set((state) => {
        if (state.agentActions[page] === undefined) return state;
        const agentActions = { ...state.agentActions };
        delete agentActions[page];
        return { agentActions };
      });
    }, AGENT_ACTION_MS);
    agentActionTimers.set(page, timer);
    set((state) => ({
      agentActions: { ...state.agentActions, [page]: { agent, summary } },
    }));
  },

  releaseAgentActivity: () => {
    for (const timer of agentActionTimers.values()) clearTimeout(timer);
    agentActionTimers.clear();
    set((state) =>
      Object.keys(state.agentActions).length === 0
        ? state
        : { agentActions: {} },
    );
  },

  createInstance: async (owner, title, profileId, url) => {
    set({ error: null, errorKind: null });
    let address: string | null;
    try {
      address = optionalAddress(url);
    } catch (error) {
      get().setFailure(error);
      return null;
    }
    try {
      const created = await unwrap(
        commands.browserInstanceCreate(
          owner,
          title ?? null,
          profileId ?? null,
          address,
        ),
      );
      set((state) => ({
        instances: upsertInstance(state.instances, created),
        error: null,
        errorKind: null,
      }));
      return created;
    } catch (error) {
      get().setFailure(error);
      return null;
    }
  },

  openInstance: async (instanceId) => {
    set({ error: null, errorKind: null });
    const instance = get().instances.find((entry) => entry.id === instanceId);
    if (instance === undefined) {
      get().setFailure(new Error(copy.instanceNotFound));
      return;
    }
    const tab = selectedTabOf(instance);
    if (tab === null) return;
    const initialTabState = get().states[tab.id];
    const request = (openRequests.get(instanceId) ?? 0) + 1;
    openRequests.set(instanceId, request);
    try {
      const state = await unwrap(commands.browserTabOpen(tab.id, false));
      if (openRequests.get(instanceId) !== request) return;
      const current = get();
      if (
        state.tabId !== tab.id ||
        state.instanceId !== instanceId ||
        current.states[tab.id] !== initialTabState ||
        !instanceHasTab(current.instances, instanceId, tab.id)
      ) {
        return;
      }
      set({
        states: { ...current.states, [state.tabId]: state },
        error: null,
        errorKind: null,
      });
    } catch (error) {
      if (openRequests.get(instanceId) !== request) return;
      const current = get();
      if (
        current.states[tab.id] !== initialTabState ||
        !instanceHasTab(current.instances, instanceId, tab.id)
      ) {
        return;
      }
      current.setFailure(error);
    }
  },

  renameInstance: async (instanceId, title) => {
    set({ error: null, errorKind: null });
    try {
      const renamed = await unwrap(
        commands.browserInstanceRename(instanceId, title),
      );
      set((state) => ({
        instances: upsertInstance(state.instances, renamed),
        error: null,
        errorKind: null,
      }));
    } catch (error) {
      get().setFailure(error);
      throw error;
    }
  },

  duplicateInstance: async (instanceId) => {
    set({ error: null, errorKind: null });
    try {
      const duplicate = await unwrap(
        commands.browserInstanceDuplicate(instanceId),
      );
      set((state) => ({
        instances: upsertInstance(state.instances, duplicate),
        error: null,
        errorKind: null,
      }));
      return duplicate;
    } catch (error) {
      get().setFailure(error);
      return null;
    }
  },

  closeInstance: async (instanceId) => {
    set({ error: null, errorKind: null });
    try {
      await unwrap(commands.browserInstanceDelete(instanceId));
      openRequests.delete(instanceId);
      set((state) => {
        const instances = state.instances.filter(
          (entry) => entry.id !== instanceId,
        );
        return {
          instances,
          states: pruneTabStates(state.states, instances),
          error: null,
          errorKind: null,
        };
      });
    } catch (error) {
      get().setFailure(error);
      throw error;
    }
  },

  loadSnapshot: async () => {
    set({ loading: true, error: null, errorKind: null });
    try {
      const snapshot = await unwrap(commands.browserRegistrySnapshot());
      get().applySnapshot(snapshot);
    } catch (error) {
      get().setFailure(error);
      set({ loading: false });
    }
  },

  applySnapshot: (snapshot) =>
    set({
      instances: snapshot.instances,
      states: indexTabStates(snapshot.tabs),
      loading: false,
      error: null,
      errorKind: null,
    }),

  applyInstances: (instances) =>
    set((state) => ({
      instances,
      states: pruneTabStates(state.states, instances),
    })),

  applyInstance: (instance) =>
    set((state) => ({ instances: upsertInstance(state.instances, instance) })),

  applyTabCreated: (tab) =>
    set((state) => ({
      instances: state.instances.map((instance) => {
        if (instance.id !== tab.instanceId) return instance;
        const exists = instance.tabs.some((entry) => entry.id === tab.id);
        const tabs = exists
          ? instance.tabs.map((entry) => (entry.id === tab.id ? tab : entry))
          : [...instance.tabs, tab];
        const selectedTabId = tab.selected ? tab.id : instance.selectedTabId;
        return { ...instance, tabs, selectedTabId };
      }),
    })),

  applyTabState: (tabState) =>
    set((state) => {
      const instance = state.instances.find(
        (entry) =>
          entry.id === tabState.instanceId &&
          entry.tabs.some((tab) => tab.id === tabState.tabId),
      );
      if (instance === undefined) return state;
      return {
        states: { ...state.states, [tabState.tabId]: tabState },
      };
    }),

  setFailure: (error) => {
    const failure = failureOf(error);
    set({ error: failure.message, errorKind: failure.kind });
  },

  clearError: () => set({ error: null, errorKind: null }),
}));

const SNAPSHOT_ATTEMPTS = 20;

/**
 * Mounted once by App: registers the registry listeners before the first snapshot, retries the
 * snapshot when an event lands during it, and only then applies events directly. An unmount
 * releases both listeners, including ones whose registration finished after the cleanup.
 */
export function useBrowserRegistrySync(): void {
  useEffect(() => {
    let disposed = false;
    let live = false;
    let eventEpoch = 0;
    const unlisteners: Array<() => void> = [];

    const onRegistryChanged = (payload: {
      instances: BrowserInstanceInfo[];
    }) => {
      if (!live) {
        eventEpoch += 1;
        return;
      }
      useBrowserRegistry.getState().applyInstances(payload.instances);
    };
    const onTabStateChanged = (payload: { state: BrowserTabState }) => {
      if (!live) {
        eventEpoch += 1;
        return;
      }
      useBrowserRegistry.getState().applyTabState(payload.state);
    };

    const listenOptional = (promise: Promise<() => void>) => {
      void promise
        .then((unlisten) => {
          if (disposed) unlisten();
          else unlisteners.push(unlisten);
        })
        .catch(() => undefined);
    };
    try {
      listenOptional(
        events.browserAgentActivity.listen(({ payload }) => {
          useBrowserRegistry
            .getState()
            .noteAgentActivity(payload.page, payload.agent, payload.summary);
        }),
      );
    } catch {
      // Activity marks are optional when the event API is unavailable.
    }
    try {
      listenOptional(
        events.browserAgentReleased.listen(() => {
          useBrowserRegistry.getState().releaseAgentActivity();
        }),
      );
    } catch {
      // Activity marks are optional when the event API is unavailable.
    }

    const setup = async () => {
      let listenFailure: unknown = null;
      try {
        const results = await Promise.allSettled([
          events.browserRegistryChanged.listen(({ payload }) =>
            onRegistryChanged(payload),
          ),
          events.browserTabStateChanged.listen(({ payload }) =>
            onTabStateChanged(payload),
          ),
        ]);
        for (const result of results) {
          if (result.status === "fulfilled") {
            if (disposed) result.value();
            else unlisteners.push(result.value);
          } else if (!disposed) {
            listenFailure = result.reason;
          }
        }
      } catch (error) {
        listenFailure = error;
      }
      if (disposed) return;

      useBrowserRegistry.setState({ loading: true });
      let lastSnapshot: BrowserRegistrySnapshot | null = null;
      for (let attempt = 0; attempt < SNAPSHOT_ATTEMPTS; attempt += 1) {
        const startedAt = eventEpoch;
        try {
          const snapshot = await unwrap(commands.browserRegistrySnapshot());
          if (disposed) return;
          lastSnapshot = snapshot;
          if (eventEpoch !== startedAt) continue;
          live = true;
          useBrowserRegistry.getState().applySnapshot(snapshot);
          if (listenFailure !== null) {
            useBrowserRegistry.getState().setFailure(listenFailure);
          }
          return;
        } catch (error) {
          if (disposed) return;
          live = true;
          useBrowserRegistry.setState({ loading: false });
          useBrowserRegistry.getState().setFailure(error);
          return;
        }
      }
      if (disposed) return;
      live = true;
      if (lastSnapshot !== null) {
        useBrowserRegistry.getState().applySnapshot(lastSnapshot);
        if (listenFailure !== null) {
          useBrowserRegistry.getState().setFailure(listenFailure);
        }
      } else {
        useBrowserRegistry.setState({ loading: false });
      }
    };

    void setup().catch((error: unknown) => {
      if (disposed) return;
      live = true;
      useBrowserRegistry.setState({ loading: false });
      useBrowserRegistry.getState().setFailure(error);
    });
    return () => {
      disposed = true;
      for (const unlisten of unlisteners.splice(0)) {
        try {
          unlisten();
        } catch {
          // The window is closing or the listener is already gone.
        }
      }
    };
  }, []);
}
