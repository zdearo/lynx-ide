import { useEffect, useRef, useState, useSyncExternalStore } from "react";

import type { AtomicSpan } from "@/bots/generated-ui/reply-blocks";

const graphemes = new Intl.Segmenter(undefined, { granularity: "grapheme" });
const MOTION_QUERY = "(prefers-reduced-motion: reduce)";
/** Most streams whose position is kept for a remount. The oldest goes first. */
const MAX_KEPT_STREAMS = 32;
/** What each stream shows, kept while its pacer is unmounted, so a remount resumes where it stopped. */
const shownByStream = new Map<string, string>();

function keepShown(key: string, text: string) {
  shownByStream.delete(key);
  shownByStream.set(key, text);
  if (shownByStream.size > MAX_KEPT_STREAMS) {
    const oldest = shownByStream.keys().next().value;
    if (oldest !== undefined) shownByStream.delete(oldest);
  }
}

/** Forgets the kept position of every stream whose key starts with `prefix` (a thread or a bot). */
export function dropStreams(prefix: string) {
  for (const key of [...shownByStream.keys()]) {
    if (key.startsWith(prefix)) shownByStream.delete(key);
  }
}

/** Forgets one stream's position: it ended without drawing its text. */
export function dropStream(key: string) {
  shownByStream.delete(key);
}

function subscribeToMotion(notify: () => void) {
  const query = window.matchMedia(MOTION_QUERY);
  query.addEventListener("change", notify);
  return () => query.removeEventListener("change", notify);
}

function motionIsReduced() {
  return window.matchMedia(MOTION_QUERY).matches;
}

/**
 * The text one step further. A step is one grapheme of prose, or a whole `lynx-ui`/`lynx-progress` block
 * at once, since its JSON is never shown. If `target` no longer continues `shown`, it is returned at once:
 * the text was changed underneath, so there is nothing to type from.
 */
/**
 * The part of `shown` that `target` keeps, cut at a grapheme boundary. When the final text is not a
 * continuation of what was drawn (normalized, or rewritten), the drawing goes back to this point and types on.
 */
export function sharedPrefix(shown: string, target: string): string {
  let agreed = 0;
  while (
    agreed < shown.length &&
    agreed < target.length &&
    shown[agreed] === target[agreed]
  ) {
    agreed += 1;
  }
  let cut = 0;
  for (const { index, segment } of graphemes.segment(target)) {
    if (index + segment.length > agreed) break;
    cut = index + segment.length;
  }
  return target.slice(0, cut);
}

export function nextPacedText(
  shown: string,
  target: string,
  spans: readonly AtomicSpan[],
): string {
  if (!target.startsWith(shown)) return sharedPrefix(shown, target);
  if (shown === target) return shown;
  const at = shown.length;
  const block = spans.find((span) => span.start <= at && at < span.end);
  if (block) return target.slice(0, block.end);
  const next = spans.find((span) => span.start > at);
  const prose = target.slice(at, next?.start ?? target.length);
  for (const { segment } of graphemes.segment(prose)) return shown + segment;
  return target;
}

export interface PacedOptions {
  /** Off: the text is shown as it is, and nothing is kept. */
  paced: boolean;
  /** The blocks of `target` that are one step each. */
  spans: readonly AtomicSpan[];
  /** Runs once the visible text has caught up with a finished `target`. */
  onDrained?: () => void;
}

/**
 * The text to show while `target` is drawn: at most one step per frame, so a burst from the provider
 * is not released at once. `streamKey` names the stream; a reply that finishes keeps its key, so its
 * text carries on instead of starting over.
 */
export function usePacedText(
  target: string,
  streamKey: string,
  { paced, spans, onDrained }: PacedOptions,
): string {
  const reduced = useSyncExternalStore(
    subscribeToMotion,
    motionIsReduced,
    () => true,
  );
  const [shown, setShown] = useState(() => shownByStream.get(streamKey) ?? "");
  const cursor = useRef(shown);
  const latest = useRef({ target, spans, onDrained });
  const frame = useRef<number | null>(null);

  useEffect(() => {
    latest.current = { target, spans, onDrained };
  });

  useEffect(() => {
    if (!paced) return;
    if (reduced) {
      cursor.current = target;
      dropStream(streamKey);
      latest.current.onDrained?.();
      return;
    }
    if (frame.current !== null) return;

    const tick = () => {
      frame.current = null;
      const goal = latest.current;
      const next = nextPacedText(cursor.current, goal.target, goal.spans);
      if (next !== cursor.current) {
        cursor.current = next;
        keepShown(streamKey, next);
        setShown(next);
      }
      if (cursor.current !== goal.target) {
        frame.current = requestAnimationFrame(tick);
      } else if (goal.onDrained) {
        dropStream(streamKey);
        goal.onDrained();
      }
    };
    frame.current = requestAnimationFrame(tick);
  }, [paced, reduced, target, streamKey]);

  useEffect(
    () => () => {
      if (frame.current !== null) cancelAnimationFrame(frame.current);
      frame.current = null;
    },
    [],
  );

  if (!paced || reduced) return target;
  return target.startsWith(shown) ? shown : sharedPrefix(shown, target);
}
