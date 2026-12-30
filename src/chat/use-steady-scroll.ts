import { useEffect, useLayoutEffect, useRef, type UIEvent } from "react";

/**
 * Follows the end of the conversation as it is written. Any other change of height, as a worker's
 * step or its block folding, leaves what is on screen where it was.
 */
export function useSteadyScroll(chat: string, items: unknown) {
  const log = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const atEnd = useRef(true);
  /** The first row on screen. A row, not something in it: a worker's steps move inside theirs. */
  const anchor = useRef<{ row: Element; top: number } | null>(null);
  /** Where the hook itself last put the view, which says nothing of the reader. */
  const placed = useRef<number | null>(null);

  const hold = () => {
    const top = log.current?.getBoundingClientRect().top;
    if (top === undefined) return;
    const rows = content.current?.children;
    if (!rows) return;
    // Rows are in order, so the first one reaching below the top is found by halves.
    let low = 0;
    let high = rows.length;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (rows[middle]!.getBoundingClientRect().bottom > top) high = middle;
      else low = middle + 1;
    }
    const row = rows[low];
    anchor.current = row ? { row, top: row.getBoundingClientRect().top } : null;
  };

  // Rows are reused across conversations, so nothing held in one means anything in another.
  useLayoutEffect(() => {
    anchor.current = null;
    if (content.current) content.current.style.minHeight = "";
  }, [chat]);

  useEffect(() => {
    const scroller = log.current;
    const body = content.current;
    if (!scroller || !body) return;
    const observer = new ResizeObserver(() => {
      const held = anchor.current;
      const moved = held?.row.isConnected
        ? held.row.getBoundingClientRect().top - held.top
        : 0;
      if (moved) {
        const wanted = scroller.scrollTop + moved;
        // Content that shrank at the end leaves room behind, or the view would slide.
        if (wanted > scroller.scrollHeight - scroller.clientHeight)
          body.style.minHeight = `${wanted + scroller.clientHeight}px`;
        scroller.scrollTop = wanted;
        placed.current = scroller.scrollTop;
      }
      hold();
    });
    observer.observe(body);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const scroller = log.current;
    if (!scroller || !atEnd.current) return;
    if (content.current) content.current.style.minHeight = "";
    scroller.scrollTop = scroller.scrollHeight;
    hold();
  }, [chat, items]);

  const onScroll = ({ currentTarget: at }: UIEvent<HTMLDivElement>) => {
    if (at.scrollTop !== placed.current)
      atEnd.current = at.scrollHeight - at.scrollTop - at.clientHeight < 40;
    placed.current = null;
    hold();
  };

  return { log, content, onScroll };
}
