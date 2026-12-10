import {
  commands,
  type PerformanceStatus,
  type UiObservationInput,
} from "@/bindings";

const HEARTBEAT_MS = 250;
const FLUSH_MS = 500;
const FRAME_WINDOW_MS = 1_000;
const FRAME_GAP_MS = 34;
const MAX_AGE_MS = 300_000;

type ObservationKind = UiObservationInput["kind"];
type ActivityKind = Exclude<ObservationKind, "frameGap" | "inputToFrame">;
type Observation = { at: number; durationMs: number };

interface Probe {
  generation: number;
  input: (eventAt: number) => void;
  activity: (kind: ActivityKind) => void;
  flush: () => Promise<void>;
  stop: () => void;
}

let probe: Probe | undefined;

/** Call from the bot composer. Neither the event nor a key or its value leaves the composer. */
export function observePerformanceInput(eventAt: number) {
  probe?.input(eventAt);
}

/** Fixed labels only. Never pass a project, bot, node, position, or message identifier. */
export function markPerformanceActivity(kind: ActivityKind) {
  probe?.activity(kind);
}

/** Keep the last batch when stopping or exporting immediately after a slowdown. */
export async function flushPerformanceProbe() {
  await probe?.flush();
}

export function syncPerformanceProbe(status: PerformanceStatus) {
  if (status.active && probe?.generation === status.generation) return;
  probe?.stop();
  probe = status.active ? startProbe(status.generation) : undefined;
}

function startProbe(generation: number): Probe {
  const pending = new Map<ObservationKind, Observation>();
  const lastMarked = new Map<ActivityKind, number>();
  const visible = () => document.visibilityState === "visible";
  let disposed = false;
  let deadline = 0;
  let heartbeat: number | undefined;
  let frame: number | undefined;
  let lastFrame = 0;
  let watchUntil = 0;
  let oldestInput: number | undefined;
  let lastFlush = performance.now();
  let sending: Promise<void> | undefined;

  // At most one (the largest) sample of each kind per batch. This bounds JSON
  // size and avoids a renderer-to-native round trip for every frame or key.
  function keep(kind: ObservationKind, at: number, durationMs: number) {
    const previous = pending.get(kind);
    if (!previous || durationMs > previous.durationMs) {
      pending.set(kind, { at, durationMs });
    }
  }

  async function flush() {
    while (sending) await sending;
    if (disposed || pending.size === 0) return;
    const now = performance.now();
    const batch: UiObservationInput[] = [];
    for (const [kind, { at, durationMs }] of pending) {
      const ageMs = Math.round(Math.max(0, now - at));
      if (ageMs <= MAX_AGE_MS) {
        batch.push({ kind, durationMs, ageMs });
      }
    }
    pending.clear();
    lastFlush = now;
    if (!batch.length) return;
    sending = commands
      .performanceUiObservations(generation, batch)
      .catch(() => {});
    try {
      await sending;
    } finally {
      sending = undefined;
    }
  }

  function tick() {
    if (disposed || !visible()) return;
    const now = performance.now();
    const delay = Math.round(now - deadline);
    if (delay >= 50) {
      void commands.performanceUiDelay(generation, delay).catch(() => {});
    }
    if (!sending && now - lastFlush >= FLUSH_MS) void flush();
    deadline = now + HEARTBEAT_MS;
    heartbeat = window.setTimeout(tick, HEARTBEAT_MS);
  }

  function nextFrame() {
    frame = undefined;
    if (disposed || !visible()) return;
    const now = performance.now();
    const gap = Math.round(now - lastFrame);
    if (gap >= FRAME_GAP_MS) {
      keep("frameGap", now, Math.min(gap, MAX_AGE_MS));
    }
    if (oldestInput !== undefined) {
      const delay = Math.round(now - oldestInput);
      keep("inputToFrame", now, Math.max(1, Math.min(delay, MAX_AGE_MS)));
      oldestInput = undefined;
    }
    lastFrame = now;
    if (now < watchUntil) frame = window.requestAnimationFrame(nextFrame);
  }

  function watchFrame(now: number) {
    watchUntil = now + FRAME_WINDOW_MS;
    if (frame !== undefined) return;
    // For the first frame, time from the request to the first opportunity;
    // the rest are intervals between callbacks, not confirmed display paints.
    lastFrame = now;
    frame = window.requestAnimationFrame(nextFrame);
  }

  function pause() {
    window.clearTimeout(heartbeat);
    heartbeat = undefined;
    if (frame !== undefined) window.cancelAnimationFrame(frame);
    frame = undefined;
    oldestInput = undefined;
  }

  function reset() {
    pause();
    if (!disposed && visible()) {
      deadline = performance.now() + HEARTBEAT_MS;
      heartbeat = window.setTimeout(tick, HEARTBEAT_MS);
    }
  }

  document.addEventListener("visibilitychange", reset);
  reset();

  return {
    generation,
    input(eventAt) {
      if (disposed || !visible()) return;
      const now = performance.now();
      // Modern Event.timeStamp is relative to timeOrigin; older WebKit can use
      // Unix milliseconds. Reject invalid clocks instead of logging huge delays.
      const timestamp =
        eventAt > 1e12 ? eventAt - performance.timeOrigin : eventAt;
      const start =
        timestamp > 0 && timestamp <= now && now - timestamp <= MAX_AGE_MS
          ? timestamp
          : now;
      oldestInput = Math.min(oldestInput ?? start, start);
      watchFrame(now);
    },
    activity(kind) {
      if (disposed || !visible()) return;
      const now = performance.now();
      if (now - (lastMarked.get(kind) ?? -Infinity) >= FLUSH_MS) {
        keep(kind, now, 0);
        lastMarked.set(kind, now);
      }
      watchFrame(now);
    },
    flush,
    stop() {
      disposed = true;
      pause();
      pending.clear();
      document.removeEventListener("visibilitychange", reset);
    },
  };
}
