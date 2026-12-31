import { describe, expect, it } from "vitest";

import { retryable, type Transcript } from "@/chat/chat-transcript";

import { botStatus } from "./bot-status";

const idle = (items: Transcript["items"] = [], busy = false): Transcript => ({
  items,
  busy,
});
const workers = { w: { parent: "c" } };

describe("botStatus", () => {
  it("ranks what waits for the person over what runs", () => {
    const asking = idle([{ kind: "question", id: 1, questions: [] }], true);
    expect(botStatus(["c"], { c: idle([], true), w: asking }, workers)).toBe(
      "needsYou",
    );
    expect(botStatus(["c"], {}, {}, { pending: 1 })).toBe("needsYou");
  });

  it("stays busy while a worker or a command runs", () => {
    expect(botStatus(["c"], { c: idle(), w: idle([], true) }, workers)).toBe(
      "waiting",
    );
    expect(botStatus(["c"], { c: idle() }, {}, { commands: 1 })).toBe(
      "working",
    );
  });

  it("says a failed turn, until the next one", () => {
    const failed = idle([{ kind: "error", text: "x" }]);
    expect(botStatus(["c"], { c: failed }, {})).toBe("failed");
    expect(botStatus(["c"], { c: idle() }, {})).toBe("ready");
  });
});

describe("retryable", () => {
  const user = { kind: "user", text: "go" } as const;

  it("offers the last message again only when it went unanswered", () => {
    const failed = idle([user, { kind: "error", text: "x" }]);
    expect(retryable(failed)).toBe(user);
    expect(retryable({ ...failed, busy: true })).toBeUndefined();
    expect(
      retryable(idle([user, { kind: "assistant", text: "done" }])),
    ).toBeUndefined();
    expect(
      retryable(idle([user, { kind: "turn", startedAt: 0, endedAt: 1 }])),
    ).toBe(user);
  });
});
