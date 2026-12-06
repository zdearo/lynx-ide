/**
 * Heavy terminal work runs one item per frame. Showing an interactive terminal takes
 * priority over background reveals, which take priority over cosmetics (GPU and refits).
 */
type Priority = "input" | "reveal" | "background";
type Work = { run: () => void };

const queues: Record<Priority, Set<Work>> = {
  input: new Set(),
  reveal: new Set(),
  background: new Set(),
};
const order = [queues.input, queues.reveal, queues.background];
let frame: number | null = null;

function schedule() {
  if (frame === null && order.some((queue) => queue.size > 0)) {
    frame = requestAnimationFrame(runNext);
  }
}

function runNext() {
  frame = null;
  for (const queue of order) {
    const next = queue.values().next().value;
    if (!next) continue;
    queue.delete(next);
    next.run();
    break;
  }
  schedule();
}

/** Queues one piece of work; cancellation removes it without consuming a render frame. */
export function queueTerminalFrame(
  run: () => void,
  priority: Priority = "background",
): () => void {
  const work = { run };
  const queue = queues[priority];
  queue.add(work);
  schedule();
  return () => {
    queue.delete(work);
  };
}
