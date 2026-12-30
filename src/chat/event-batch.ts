import type { ChatEvent } from "@/bindings";

/** Long enough to gather what arrives together, short enough to read as live. */
const DELAY_MS = 32;

type Apply = (session: string, event: ChatEvent) => void;

/**
 * Streamed text waits a moment and lands once, so the screen is not redrawn for each piece.
 * Anything else lands at once, after the text that came before it.
 */
export function eventBatch(apply: Apply) {
  let waiting: { session: string; event: ChatEvent }[] = [];
  let timer: ReturnType<typeof setTimeout> | undefined;

  const flush = () => {
    clearTimeout(timer);
    timer = undefined;
    const due = waiting;
    waiting = [];
    for (const { session, event } of due) apply(session, event);
  };

  const push = (session: string, event: ChatEvent) => {
    if (event.type !== "message" && event.type !== "thought") {
      flush();
      apply(session, event);
      return;
    }
    const last = [...waiting].reverse().find((w) => w.session === session);
    if (last && last.event.type === event.type)
      last.event = {
        type: event.type,
        text: last.event.text + event.text,
      };
    else waiting.push({ session, event });
    timer ??= setTimeout(flush, DELAY_MS);
  };

  return { push, flush };
}
