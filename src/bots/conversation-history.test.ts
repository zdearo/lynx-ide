import { describe, expect, it } from "vitest";

import type { ChatMessage } from "@/bindings";
import {
  aroundMessage,
  extendHistory,
  historyRange,
  savedReadingPosition,
  saveReadingPosition,
} from "@/bots/conversation-history";

const history = (count: number): ChatMessage[] =>
  Array.from({ length: count }, (_, index) => ({
    id: String(index),
    at: index,
    text: "A message",
    author: "user",
    speaker: null,
  }));

describe("conversation view history", () => {
  it("starts on recent rows without modifying history", () => {
    const messages = history(400);
    expect(historyRange(messages, null)).toEqual({ start: 370, end: 400 });
    expect(messages).toHaveLength(400);
    expect(historyRange(history(12), null)).toEqual({ start: 0, end: 12 });
  });

  it("prepends older rows without changing the end, and keeps a live end live", () => {
    const messages = history(400);
    const page = extendHistory(messages, historyRange(messages, null), "older");
    expect(historyRange(messages, page)).toEqual({ start: 340, end: 400 });
    expect(historyRange(history(402), page)).toEqual({ start: 340, end: 402 });
  });

  it("opens a bounded page around an old message and can page toward the live end", () => {
    const messages = history(400);
    const page = aroundMessage(messages, "13");
    const range = historyRange(messages, page);
    expect(range).toEqual({ start: 0, end: 30 });
    expect(historyRange(history(402), page)).toEqual(range);
    expect(
      historyRange(messages, extendHistory(messages, range, "newer")),
    ).toEqual({ start: 0, end: 60 });
  });

  it("pins an anchor inside the tail even as replies arrive before the scroll event", () => {
    const page = aroundMessage(history(400), "375");
    expect(historyRange(history(400), page)).toEqual({ start: 370, end: 400 });
    expect(historyRange(history(406), page)).toEqual({ start: 370, end: 406 });
    expect(historyRange(history(406), null)).toEqual({ start: 376, end: 406 });
  });

  it("falls back to the live end if a saved message is no longer present", () => {
    expect(aroundMessage(history(12), "399")).toBeNull();
    expect(
      historyRange(history(40), { first: "missing", last: "gone" }),
    ).toEqual({ start: 10, end: 40 });
  });

  it("remembers position by thread and clears it when following latest", () => {
    saveReadingPosition("a", { id: "13", offset: -18 });
    saveReadingPosition("b", { id: "7", offset: 50 });
    expect(savedReadingPosition("a")).toEqual({ id: "13", offset: -18 });
    saveReadingPosition("a", null);
    expect(savedReadingPosition("a")).toBeUndefined();
    expect(savedReadingPosition("b")).toEqual({ id: "7", offset: 50 });
    saveReadingPosition("b", null);
  });
});
