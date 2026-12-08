/**
 * Heavy terminal work runs one item per frame. Showing an interactive terminal takes
 * priority over background reveals, which take priority over cosmetics (GPU and refits).
 */
type Priority = "input" | "reveal" | "background";
type Work = {
  run: () => void;
  ready: () => boolean;
  priority: Priority | (() => Priority);
};

const ranks = { input: 0, reveal: 1, background: 2 };
const pending = new Set<Work>();
let frame: number | null = null;

/** A blocked job stays queued without polling every frame. Its owner wakes the queue when it can run. */
export function wakeTerminalFrames() {
  if (frame !== null) return;
  for (const work of pending) {
    if (!work.ready()) continue;
    frame = requestAnimationFrame(runNext);
    return;
  }
}

function runNext() {
  frame = null;
  let next: Work | undefined;
  let best = Infinity;
  for (const work of pending) {
    if (!work.ready()) continue;
    const priority =
      typeof work.priority === "function" ? work.priority() : work.priority;
    const rank = ranks[priority];
    if (rank >= best) continue;
    next = work;
    best = rank;
    if (rank === 0) break;
  }
  try {
    if (next) {
      pending.delete(next);
      next.run();
    }
  } finally {
    wakeTerminalFrames();
  }
}

/** Queues one piece of work; cancellation removes it without consuming a render frame. */
export function queueTerminalFrame(
  run: () => void,
  priority: Work["priority"] = "background",
  ready: () => boolean = () => true,
): () => void {
  const work = { run, ready, priority };
  pending.add(work);
  wakeTerminalFrames();
  return () => {
    pending.delete(work);
  };
}
