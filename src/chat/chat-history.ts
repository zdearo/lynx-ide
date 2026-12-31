import {
  restored,
  shownRows,
  type ChatItem,
  type Transcript,
} from "./chat-transcript";
import { turnStarts } from "./chat-window";

/** How much of a saved conversation is on screen. */
export interface History {
  /** Asks for the page above; none when the start of the conversation is shown. */
  before: number | null;
  loading: boolean;
  /** Rows and turns put above since the newest page, so those below keep their place. */
  rowsAbove: number;
  turnsAbove: number;
}

export const wholeHistory: History = {
  before: null,
  loading: false,
  rowsAbove: 0,
  turnsAbove: 0,
};

/** Where the last turn begins: its message, or its head when nobody asked. */
const lastTurn = (items: ChatItem[]) => {
  let head = items.length - 1;
  while (head >= 0 && items[head]?.kind !== "turn") head -= 1;
  return head > 0 && items[head - 1]?.kind === "user" ? head - 1 : head;
};

/** The newest saved page, under what this window already saw happen. */
export function newestPage(json: string, live?: Transcript): Transcript {
  const saved = restored(json);
  if (!live) return saved;
  const from = lastTurn(live.items);
  const cut = lastTurn(saved.items);
  const asked = (item?: ChatItem) =>
    item?.kind === "user" ? item.text : undefined;
  // A turn seen from its start replaces the saved copy of it.
  const same =
    from >= 0 &&
    cut >= 0 &&
    asked(live.items[from]) !== undefined &&
    asked(live.items[from]) === asked(saved.items[cut]);
  const items = same
    ? [...saved.items.slice(0, cut), ...live.items.slice(from)]
    : [...saved.items, ...live.items];
  return { ...live, items };
}

/** The transcript with an older page on top, and what that moved. */
export function olderPage(
  json: string,
  before: number | null,
  transcript: Transcript,
  history: History,
): { transcript: Transcript; history: History } {
  const items = [...restored(json).items, ...transcript.items];
  const old = shownRows(transcript.items);
  const rows = shownRows(items);
  return {
    transcript: { ...transcript, items },
    history: {
      before,
      loading: false,
      rowsAbove: history.rowsAbove + rows.length - old.length,
      turnsAbove:
        history.turnsAbove + turnStarts(rows).length - turnStarts(old).length,
    },
  };
}
