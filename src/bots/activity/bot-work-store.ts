import { useEffect } from "react";
import { create } from "zustand";

import { commands, events, type BotWorkItem } from "@/bindings";
import { unwrap } from "@/lib/ipc-result";
import { onTeamChanged } from "@/team/team-backend";

type WorkRead = {
  rows: readonly BotWorkItem[];
  loading: boolean;
  unavailable: boolean;
};
const initial: WorkRead = { rows: [], loading: true, unavailable: false };
const useWorkStore = create<Record<string, WorkRead>>(() => ({}));

type Listener = {
  refs: number;
  busy: boolean;
  dirty: boolean;
  timer?: ReturnType<typeof setTimeout>;
  unlisten: () => void;
};

const listeners = new Map<string, Listener>();
const scopeOf = (bot: string, origin: string | null) =>
  `${bot}\n${origin ?? ""}`;

function observe(bot: string, origin: string | null) {
  const scope = scopeOf(bot, origin);
  const known = listeners.get(scope);
  if (known) {
    known.refs++;
    return () => release(scope, known);
  }

  const entry: Listener = {
    refs: 1,
    busy: false,
    dirty: false,
    unlisten: () => {},
  };
  const rerun = () => {
    if (entry.refs === 0) return;
    entry.dirty = true;
    if (entry.busy || entry.timer !== undefined) return;
    entry.timer = setTimeout(() => {
      entry.timer = undefined;
      if (entry.refs === 0) return;
      entry.dirty = false;
      entry.busy = true;
      void unwrap(commands.botsWork(bot, origin))
        .then((rows) => {
          if (listeners.get(scope) !== entry) return;
          useWorkStore.setState({
            [scope]: { rows, loading: false, unavailable: false },
          });
        })
        .catch(() => {
          if (listeners.get(scope) !== entry) return;
          useWorkStore.setState((state) => ({
            [scope]: {
              rows: state[scope]?.rows ?? [],
              loading: false,
              unavailable: true,
            },
          }));
        })
        .finally(() => {
          entry.busy = false;
          if (entry.dirty) rerun();
        });
    }, 60);
  };
  listeners.set(scope, entry);
  const stopTeam = onTeamChanged(rerun);
  const stopAgent = events.agentStatusChanged.listen(rerun);
  entry.unlisten = () => {
    clearTimeout(entry.timer);
    stopTeam();
    void stopAgent.then((remove) => remove());
  };
  rerun();
  return () => release(scope, entry);
}

function release(scope: string, entry: Listener) {
  if (--entry.refs > 0) return;
  entry.unlisten();
  listeners.delete(scope);
  useWorkStore.setState((state) => {
    const next = { ...state };
    delete next[scope];
    return next;
  }, true);
}

/** Event invalidation reads authoritative Team rows, never terminal output or a per-row timer. */
export function useBotWork(
  bot: string | null,
  origin: string | null = null,
): WorkRead {
  const scope = bot ? scopeOf(bot, origin) : null;
  const state = useWorkStore((read) =>
    scope ? (read[scope] ?? initial) : initial,
  );
  useEffect(() => {
    if (bot) return observe(bot, origin);
  }, [bot, origin]);
  return state;
}

/** The closed inspector and its rows share the same event-backed read. */
export function useWorkAttention(
  scopes: ReadonlyArray<readonly [bot: string, origin: string | null]>,
) {
  const count = useWorkStore((state) =>
    scopes.reduce((sum, [bot, origin]) => {
      const read = state[scopeOf(bot, origin)];
      if (!read || read.unavailable) return sum;
      return sum + read.rows.filter((row) => row.status === "needsYou").length;
    }, 0),
  );
  // Observe by the scope key, not the array identity: a caller that rebuilds
  // the array each render would tear down and re-observe on every render.
  const scopesKey = scopes
    .map(([bot, origin]) => scopeOf(bot, origin))
    .join("\0");
  useEffect(() => {
    const stops = scopes.map(([bot, origin]) => observe(bot, origin));
    return () => stops.forEach((stop) => stop());
    // eslint-disable-next-line react-hooks/exhaustive-deps -- scopesKey carries the scopes' identity
  }, [scopesKey]);
  return count;
}
