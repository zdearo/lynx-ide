import { useEffect } from "react";
import { create } from "zustand";

import { commands, events, type ConnectionView } from "@/bindings";
import { unwrap } from "@/lib/ipc-result";

export type ConnectionsRead = {
  connections: ConnectionView[] | undefined;
  loading: boolean;
  unavailable: boolean;
};

const initial: ConnectionsRead = {
  connections: undefined,
  loading: true,
  unavailable: false,
};
export const useConnectionsStore = create<Record<string, ConnectionsRead>>(
  () => ({}),
);

type Observer = {
  refs: number;
  busy: boolean;
  dirty: boolean;
  // Promoted mutation results outrank snapshots fetched before the mutation.
  epoch: number;
  timer?: ReturnType<typeof setTimeout>;
  lastReadAt?: number;
};

type Hub = { ready: boolean; listening: boolean; stop: () => void };
const observers = new Map<string, Observer>();
let hub: Hub | undefined;

const EVENT_COALESCE_MS = 100;
const POLL_MS = 5000;
const RECOVERY_POLL_MS = 30_000;

function fetchNow(botId: string, entry: Observer) {
  if (document.hidden || entry.busy || observers.get(botId) !== entry) return;
  clearTimeout(entry.timer);
  entry.timer = undefined;
  const epoch = entry.epoch;
  entry.lastReadAt = Date.now();
  entry.busy = true;
  entry.dirty = false;
  void unwrap(commands.botsConnections(botId, { action: "list" }))
    .then((next) => {
      if (observers.get(botId) !== entry || entry.epoch !== epoch) return;
      const previous = useConnectionsStore.getState()[botId];
      if (
        previous &&
        !previous.unavailable &&
        sameRows(previous.connections, next.connections)
      ) {
        return;
      }
      useConnectionsStore.setState({
        [botId]: {
          connections: next.connections,
          loading: false,
          unavailable: false,
        },
      });
    })
    .catch(() => {
      if (observers.get(botId) !== entry || entry.epoch !== epoch) return;
      const previous = useConnectionsStore.getState()[botId];
      if (previous?.unavailable) return;
      useConnectionsStore.setState({
        [botId]: {
          connections: previous?.connections,
          loading: false,
          unavailable: true,
        },
      });
    })
    .finally(() => {
      entry.busy = false;
      if (entry.dirty) queueRead(botId, entry);
    });
}

function sameRows(
  previous: ConnectionView[] | undefined,
  next: ConnectionView[],
) {
  return (
    previous?.length === next.length &&
    previous.every((row, index) => {
      const other = next[index];
      return (
        row.id === other.id &&
        row.kind === other.kind &&
        row.repo === other.repo &&
        row.relay === other.relay &&
        row.url === other.url &&
        row.localUrl === other.localUrl &&
        row.signingVersion === other.signingVersion &&
        row.enabled === other.enabled &&
        row.tested === other.tested &&
        row.shared === other.shared &&
        row.needsRepositoryAccess === other.needsRepositoryAccess &&
        row.needsReconfiguration === other.needsReconfiguration &&
        row.recent.length === other.recent.length &&
        row.recent.every((receipt, index) => {
          const nextReceipt = other.recent[index];
          return (
            receipt.id === nextReceipt.id &&
            receipt.at === nextReceipt.at &&
            receipt.kind === nextReceipt.kind &&
            receipt.runId === nextReceipt.runId
          );
        })
      );
    })
  );
}

function queueRead(botId: string, entry: Observer) {
  if (observers.get(botId) !== entry) return;
  entry.dirty = true;
  if (document.hidden || entry.busy || entry.timer !== undefined) return;
  entry.timer = setTimeout(() => {
    entry.timer = undefined;
    fetchNow(botId, entry);
  }, EVENT_COALESCE_MS);
}

function startHub() {
  const active: Hub = { ready: false, listening: false, stop: () => {} };
  hub = active;
  let unlisten: (() => void) | undefined;
  const ready = () => {
    if (hub !== active) return;
    active.ready = true;
    // Read after registering so changes during initial load can't fall between list and listen.
    for (const [botId, entry] of observers) {
      // An unusually slow listener registration can overlap the polling fallback.
      if (entry.busy) queueRead(botId, entry);
      else fetchNow(botId, entry);
    }
  };
  void events.botConnectionsChanged
    .listen(({ payload }) => {
      if (hub !== active) return;
      const entry = observers.get(payload.bot);
      if (entry) queueRead(payload.bot, entry);
    })
    .then(
      (stop) => {
        if (hub !== active) stop();
        else {
          unlisten = stop;
          active.listening = true;
          ready();
        }
      },
      // A listener failure must not prevent the initial read; fallback remains active.
      ready,
    );
  const onVisibility = () => {
    if (document.hidden) return;
    for (const [botId, entry] of observers) queueRead(botId, entry);
  };
  document.addEventListener("visibilitychange", onVisibility);
  const fallback = setInterval(() => {
    if (document.hidden) return;
    const now = Date.now();
    const state = useConnectionsStore.getState();
    for (const [botId, entry] of observers) {
      if (entry.busy || entry.timer !== undefined) continue;
      const other = state[botId];
      const needsRecovery = other?.unavailable || !active.listening;
      // Deliveries arrive over the local receiver and notify through the event hub;
      // polling is only a recovery path for a missed notification.
      const period = needsRecovery ? POLL_MS : RECOVERY_POLL_MS;
      if (entry.lastReadAt === undefined || now - entry.lastReadAt >= period) {
        fetchNow(botId, entry);
      }
    }
  }, POLL_MS);
  active.stop = () => {
    unlisten?.();
    document.removeEventListener("visibilitychange", onVisibility);
    clearInterval(fallback);
  };
}

export function observeBotConnections(botId: string) {
  const known = observers.get(botId);
  if (known) {
    known.refs++;
    return () => release(botId, known);
  }

  const entry: Observer = { refs: 1, busy: false, dirty: false, epoch: 0 };
  observers.set(botId, entry);
  if (!hub) startHub();
  else if (hub.ready) fetchNow(botId, entry);
  return () => release(botId, entry);
}

function release(botId: string, entry: Observer) {
  if (--entry.refs > 0) return;
  clearTimeout(entry.timer);
  observers.delete(botId);
  if (!observers.size) {
    const idle = hub;
    hub = undefined;
    idle?.stop();
  }
  useConnectionsStore.setState((state) => {
    const next = { ...state };
    delete next[botId];
    return next;
  }, true);
}

/** One read per bot is shared across panels; the window listens to invalidation events once. */
export function useBotConnections(botId: string | null): ConnectionsRead {
  const state = useConnectionsStore((read) =>
    botId ? (read[botId] ?? initial) : initial,
  );
  useEffect(() => {
    if (botId) return observeBotConnections(botId);
  }, [botId]);
  return state;
}

/** Show a mutation's own answer immediately without letting an older read undo it. */
export function setBotConnections(
  botId: string,
  connections: ConnectionView[],
) {
  const entry = observers.get(botId);
  if (!entry) return;
  entry.epoch += 1;
  useConnectionsStore.setState({
    [botId]: { connections, loading: false, unavailable: false },
  });
  // An authenticated receipt can arrive after the response was read on the backend.
  queueRead(botId, entry);
}
