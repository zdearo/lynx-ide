import { describe, expect, it } from "vitest";

import type { ChatEvent } from "@/bindings";

import { applyEvent, emptyTranscript } from "./chat-transcript";

const run = (...events: ChatEvent[]) =>
  events.reduce(applyEvent, { ...emptyTranscript, busy: true });

const tool = {
  id: "1",
  title: null,
  kind: null,
  status: null,
  diffs: [],
};

describe("applyEvent", () => {
  it("joins the pieces of one message", () => {
    const state = run(
      { type: "thought", text: "hm" },
      { type: "message", text: "Do" },
      { type: "message", text: "ne" },
    );
    expect(state.items).toEqual([
      { kind: "thought", text: "hm" },
      { kind: "assistant", text: "Done" },
    ]);
  });

  it("updates a tool call in place, keeping what the update omits", () => {
    const state = run(
      { type: "tool", ...tool, title: "bash", status: "pending" },
      { type: "tool", ...tool, status: "completed" },
    );
    expect(state.items).toEqual([
      {
        kind: "tool",
        tool: { ...tool, title: "bash", status: "completed" },
      },
    ]);
  });

  it("drops an unanswered permission when the turn ends", () => {
    const state = run(
      { type: "permission", id: 1, tool, choices: [] },
      { type: "turnEnded", stopReason: "cancelled" },
    );
    expect(state).toEqual({ items: [], busy: false });
  });
});
