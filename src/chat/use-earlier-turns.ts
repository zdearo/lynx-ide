import { useEffect, useRef, useState, type RefObject } from "react";

import { useChatStore } from "./chat-store";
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
  const history = useChatStore((state) => state.history[chat]);
  const older = history?.before != null;
  const added = history?.turnsAbove ?? 0;
  const starts = turnStarts(rows);
  const latest = Math.max(0, starts.length - TURNS_PER_PAGE);
  // Fixed once known, so turns arriving below never take rows away above. Counted from the newest
  // page, as older ones are put above it.
  const [from, setFrom] = useState<{ chat: string; turn: number }>();
  const turn = from?.chat === chat ? Math.max(0, from.turn + added) : latest;
  if (from?.chat !== chat && starts.length > 0)
    setFrom({ chat, turn: latest - added });
  const more = useRef<HTMLDivElement>(null);
  const above = turn > 0 || older;

  // Watched again after each page: a top still in sight asks for the next one.
  useEffect(() => {
    const mark = more.current;
    if (!mark) return;
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (!entry?.isIntersecting) return;
        observer.disconnect();
        if (turn > 0)
          setFrom({ chat, turn: Math.max(0, turn - TURNS_PER_PAGE) - added });
        else void useChatStore.getState().readEarlier(chat);
      },
      { root: log.current, rootMargin: "600px 0px 0px" },
    );
    observer.observe(mark);
    return () => observer.disconnect();
  }, [chat, turn, added, above, log]);

  return { first: turn === 0 ? 0 : (starts[turn] ?? 0), more, above };
}
