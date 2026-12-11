import { useEffect } from "react";
import { create } from "zustand";

import { commands, type ConnectionView } from "@/bindings";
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
const useConnectionsStore = create<Record<string, ConnectionsRead>>(() => ({}));

type Listener = {
  refs: number;
  busy: boolean;
  // Bumped by a mutation's result, so a poll that started earlier cannot
  // land after it with older rows.
  epoch: number;
  unlisten: () => void;
};

const listeners = new Map<string, Listener>();
const POLL_MS = 5000;

function fetchNow(botId: string, entry: Listener) {
  if (entry.busy || document.hidden) return;
  const epoch = entry.epoch;
  entry.busy = true;
  void unwrap(commands.botsConnections(botId, { action: "list" }))
    .then((next) => {
      if (listeners.get(botId) !== entry || entry.epoch !== epoch) return;
      useConnectionsStore.setState({
        [botId]: {
          connections: next.connections,
          loading: false,
          unavailable: false,
        },
      });
    })
    .catch(() => {
      if (listeners.get(botId) !== entry || entry.epoch !== epoch) return;
      useConnectionsStore.setState((state) => ({
        [botId]: {
          connections: state[botId]?.connections,
          loading: false,
          unavailable: true,
        },
      }));
    })
    .finally(() => {
      entry.busy = false;
    });
}

function observe(botId: string) {
  const known = listeners.get(botId);
  if (known) {
    known.refs++;
    return () => release(botId, known);
  }

  const entry: Listener = {
    refs: 1,
    busy: false,
    epoch: 0,
    unlisten: () => {},
  };
  listeners.set(botId, entry);
  const onVisibility = () => {
    if (!document.hidden) fetchNow(botId, entry);
  };
  document.addEventListener("visibilitychange", onVisibility);
  const interval = window.setInterval(() => fetchNow(botId, entry), POLL_MS);
  entry.unlisten = () => {
    window.clearInterval(interval);
    document.removeEventListener("visibilitychange", onVisibility);
  };
  fetchNow(botId, entry);
  return () => release(botId, entry);
}

function release(botId: string, entry: Listener) {
  if (--entry.refs > 0) return;
  entry.unlisten();
  listeners.delete(botId);
  useConnectionsStore.setState((state) => {
    const next = { ...state };
    delete next[botId];
    return next;
  }, true);
}

/**
 * The one polled read of a bot's connections, shared by every surface that
 * shows them: one fetch at a time per bot, paused while the page is hidden.
 */
export function useBotConnections(botId: string | null): ConnectionsRead {
  const state = useConnectionsStore((read) =>
    botId ? (read[botId] ?? initial) : initial,
  );
  useEffect(() => {
    if (botId) return observe(botId);
  }, [botId]);
  return state;
}

/** A mutation's own result replaces the polled rows at once. */
export function setBotConnections(
  botId: string,
  connections: ConnectionView[],
) {
  const entry = listeners.get(botId);
  if (entry) entry.epoch += 1;
  useConnectionsStore.setState({
    [botId]: { connections, loading: false, unavailable: false },
  });
}

/** Ask for a fresh read now, instead of waiting for the next poll tick. */
export function invalidateBotConnections(botId: string) {
  const entry = listeners.get(botId);
  if (!entry) return;
  entry.epoch += 1;
  fetchNow(botId, entry);
}
