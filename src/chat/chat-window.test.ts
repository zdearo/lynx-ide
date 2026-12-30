import { describe, expect, it } from "vitest";

import { chatRows, type ChatItem } from "./chat-transcript";
import { sameRow, turnStarts } from "./chat-window";

const items: ChatItem[] = [
  { kind: "user", text: "a" },
  { kind: "turn", startedAt: 1, endedAt: 2 },
  { kind: "thought", text: "hm" },
  // The agent woke up by itself.
  { kind: "turn", startedAt: 3 },
];

describe("chat window", () => {
  it("starts a turn at its message, or at its head without one", () => {
    expect(turnStarts(chatRows(items))).toEqual([0, 3]);
  });

  it("takes a rebuilt row with the same things as the same", () => {
    const before = chatRows(items);
    const after = chatRows([...items]);
    expect(before.every((row, i) => sameRow(row, after[i]!))).toBe(true);
    const more = chatRows([...items.slice(0, 3), { ...items[2]! }]);
    expect(sameRow(before[2]!, more[2]!)).toBe(false);
  });

  it("takes a rebuilt block of changed files as the same", () => {
    const edit: ChatItem = {
      kind: "tool",
      tool: {
        id: "1",
        title: null,
        kind: "edit",
        status: "completed",
        diffs: [{ path: "a.ts", oldText: "a", newText: "b" }],
      },
    };
    expect(sameRow(chatRows([edit])[0]!, chatRows([edit])[0]!)).toBe(true);
  });
});
