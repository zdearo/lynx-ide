import { useEffect, useRef, useState, type RefObject } from "react";

import type { ChatRow } from "./chat-transcript";
import { TURNS_PER_PAGE, turnStarts } from "./chat-window";

/**
 * Draws the latest turns, and the ones before them as the reader nears the top. `first` is the row
 * drawn first; `more` marks the top, above the rows.
 */
export function useEarlierTurns(
  chat: string,
  rows: ChatRow[],
  log: RefObject<HTMLDivElement | null>,
) {
  const starts = turnStarts(rows);
  const latest = Math.max(0, starts.length - TURNS_PER_PAGE);
  // Fixed once known, so turns arriving below never take rows away above.
  const [from, setFrom] = useState<{ chat: string; turn: number }>();
  const turn = from?.chat === chat ? from.turn : latest;
  if (from?.chat !== chat && starts.length > 0) setFrom({ chat, turn: latest });
  const more = useRef<HTMLDivElement>(null);

  // Watched again after each page: a top still in sight asks for the next one.
  useEffect(() => {
    const mark = more.current;
    if (!mark) return;
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (!entry?.isIntersecting) return;
        observer.disconnect();
        setFrom({ chat, turn: Math.max(0, turn - TURNS_PER_PAGE) });
      },
      { root: log.current, rootMargin: "600px 0px 0px" },
    );
    observer.observe(mark);
    return () => observer.disconnect();
  }, [chat, turn, log]);

  return { first: turn === 0 ? 0 : (starts[turn] ?? 0), more };
}
