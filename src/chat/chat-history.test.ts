import { describe, expect, it } from "vitest";

import { newestPage, olderPage, wholeHistory } from "./chat-history";
import type { ChatItem, Transcript } from "./chat-transcript";

const turn = (text: string, reply?: string): ChatItem[] => [
  { kind: "user", text },
  { kind: "turn", startedAt: 1, endedAt: 2 },
  ...(reply ? [{ kind: "assistant" as const, text: reply }] : []),
];
const page = (...items: ChatItem[][]) => JSON.stringify(items.flat());
const live = (items: ChatItem[]): Transcript => ({ items, busy: true });

describe("a saved conversation", () => {
  it("takes the turn this window saw begin instead of its saved copy", () => {
    const merged = newestPage(
      page(turn("one", "ok"), turn("two")),
      live(turn("two", "still going")),
    );
    expect(merged.busy).toBe(true);
    expect(merged.items.map((item) => item.kind)).toEqual(
      [...turn("one", "ok"), ...turn("two", "x")].map((item) => item.kind),
    );
    expect(merged.items.at(-1)).toMatchObject({ text: "still going" });
  });

  it("keeps what arrived without a turn of its own after the saved items", () => {
    const merged = newestPage(
      page(turn("one")),
      live([{ kind: "assistant", text: "tail" }]),
    );
    expect(merged.items).toHaveLength(3);
  });

  it("counts what an older page puts above", () => {
    const older = olderPage(
      page(turn("one", "a"), turn("two", "b")),
      null,
      { items: turn("three", "c"), busy: false },
      { ...wholeHistory, before: 9 },
    );
    expect(older.history).toMatchObject({
      before: null,
      rowsAbove: 6,
      turnsAbove: 2,
    });
    expect(older.transcript.items).toHaveLength(9);
  });
});
