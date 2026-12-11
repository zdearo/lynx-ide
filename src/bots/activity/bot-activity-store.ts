import { create } from "zustand";

import { commands, type ActivityRun, type ActivitySnapshot } from "@/bindings";
import { unwrap } from "@/lib/ipc-result";

export interface ActivityView {
  byReply: Readonly<Record<string, ActivityRun>>;
  running: ActivityRun | null;
  unavailable: boolean;
}

const EMPTY: ActivityView = { byReply: {}, running: null, unavailable: false };
export const noActivity = EMPTY;
export const useBotActivityStore = create<Record<string, ActivityView>>(
  () => ({}),
);

type Read = {
  visible: Map<symbol, readonly string[]>;
  timer?: ReturnType<typeof setTimeout>;
  inFlight: boolean;
  dirty: boolean;
  revision: number | null;
};

const reads = new Map<string, Read>();

function sameRun(before: ActivityRun | undefined, after: ActivityRun) {
  return (
    before?.id === after.id &&
    before.finishedAtMs === after.finishedAtMs &&
    before.state === after.state &&
    before.omitted === after.omitted &&
    before.steps.length === after.steps.length &&
    before.steps.every((step, index) => step.state === after.steps[index].state)
  );
}

function project(
  result: ActivitySnapshot,
  prior: ActivityView,
  visible: ReadonlySet<string>,
): ActivityView {
  const byReply = { ...prior.byReply };
  for (const reply of result.removedReplies) delete byReply[reply];
  const seen = new Set<string>();
  for (const run of result.runs) {
    if (seen.has(run.replyId)) continue;
    seen.add(run.replyId);
    if (!sameRun(byReply[run.replyId], run)) byReply[run.replyId] = run;
  }
  // Keep the recent projections and any reply the person asked to inspect.
  const bounded = Object.fromEntries(
    Object.entries(byReply)
      .sort(
        ([idA, a], [idB, b]) =>
          Number(visible.has(idA)) - Number(visible.has(idB)) ||
          (a.startedAtMs ?? 0) - (b.startedAtMs ?? 0),
      )
      .slice(-140),
  );
  return {
    byReply: bounded,
    running:
      Object.values(bounded)
        .reverse()
        .find((run) => run.state === "running") ?? null,
    unavailable: false,
  };
}

function schedule(thread: string, read: Read) {
  read.dirty = true;
  if (read.timer !== undefined || read.inFlight) return;
  read.timer = setTimeout(() => {
    read.timer = undefined;
    if (reads.get(thread) !== read || read.visible.size === 0) return;
    read.inFlight = true;
    read.dirty = false;
    const history = useBotActivityStore.getState()[thread]?.byReply ?? {};
    const visible = new Set([...read.visible.values()].flat());
    const replies = [...visible]
      .filter((id) => !Object.hasOwn(history, id))
      .slice(-100);
    void unwrap(commands.botsActivity(thread, read.revision, replies))
      .then((result) => {
        if (reads.get(thread) !== read) return;
        read.revision = result.revision;
        useBotActivityStore.setState((state) => ({
          [thread]: project(result, state[thread] ?? EMPTY, visible),
        }));
      })
      .catch(() => {
        if (reads.get(thread) !== read) return;
        useBotActivityStore.setState((state) => ({
          [thread]: { ...(state[thread] ?? EMPTY), unavailable: true },
        }));
      })
      .finally(() => {
        read.inFlight = false;
        if (read.dirty && reads.get(thread) === read) schedule(thread, read);
      });
  }, 60);
}

/** Only the visible views subscribe; one IPC read is shared by every surface of this conversation. */
export function observeBotActivity(thread: string, replies: readonly string[]) {
  const read = reads.get(thread) ?? {
    visible: new Map<symbol, readonly string[]>(),
    inFlight: false,
    dirty: false,
    revision: null,
  };
  const subscriber = Symbol();
  read.visible.set(subscriber, replies);
  reads.set(thread, read);
  schedule(thread, read);
  return () => {
    read.visible.delete(subscriber);
    if (read.visible.size !== 0) return;
    queueMicrotask(() => {
      if (read.visible.size !== 0 || reads.get(thread) !== read) return;
      clearTimeout(read.timer);
      reads.delete(thread);
      useBotActivityStore.setState((state) => {
        const next = { ...state };
        delete next[thread];
        return next;
      }, true);
    });
  };
}

export function invalidateBotActivity(thread: string) {
  const read = reads.get(thread);
  if (read) schedule(thread, read);
}
