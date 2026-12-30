import { describe, expect, it, vi } from "vitest";

import { eventBatch } from "./event-batch";

describe("event batch", () => {
  it("joins streamed text and keeps it ahead of what follows", () => {
    vi.useFakeTimers();
    const seen: unknown[] = [];
    const batch = eventBatch((session, event) => seen.push([session, event]));
    batch.push("a", { type: "message", text: "he" });
    batch.push("b", { type: "message", text: "x" });
    batch.push("a", { type: "message", text: "llo" });
    expect(seen).toEqual([]);
    batch.push("a", { type: "turnEnded", stopReason: "end_turn" });
    expect(seen).toEqual([
      ["a", { type: "message", text: "hello" }],
      ["b", { type: "message", text: "x" }],
      ["a", { type: "turnEnded", stopReason: "end_turn" }],
    ]);
    batch.push("a", { type: "thought", text: "t" });
    vi.advanceTimersByTime(32);
    expect(seen).toHaveLength(4);
    vi.useRealTimers();
  });
});
