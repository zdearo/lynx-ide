import { describe, expect, it } from "vitest";

import type { ChatEvent } from "@/bindings";

import {
  applyEvent,
  chatActivity,
  chatRows,
  plainLine,
  emptyTranscript,
  pairOf,
  retryable,
  shownRows,
  restored,
  tokensPerSecond,
  workedFor,
} from "./chat-transcript";

const run = (...events: ChatEvent[]) =>
  events.reduce((state, event) => applyEvent(state, event, 5000), {
    ...emptyTranscript,
    busy: true,
  });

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

  it("stops the clock of the turn", () => {
    const state = applyEvent(
      { items: [{ kind: "turn", startedAt: 1000 }], busy: true },
      { type: "turnEnded", stopReason: "end_turn" },
      5000,
    );
    expect(state.items).toEqual([
      { kind: "turn", startedAt: 1000, endedAt: 5000 },
    ]);
  });
});

describe("chatRows", () => {
  it("groups the steps taken in a row, where they happened", () => {
    const rows = chatRows([
      { kind: "user", text: "a" },
      { kind: "turn", startedAt: 0 },
      { kind: "thought", text: "hm" },
      { kind: "tool", tool },
      { kind: "assistant", text: "done" },
      { kind: "tool", tool },
    ]);
    expect(rows.map((row) => row.kind)).toEqual([
      "user",
      "turn",
      "steps",
      "assistant",
      "steps",
    ]);
    expect(rows[1]).toMatchObject({ steps: 3 });
    expect(rows[2]).toMatchObject({
      steps: [{ kind: "thought" }, { kind: "tool" }],
    });
  });

  it("formats the time worked", () => {
    expect(workedFor(0)).toBe("0m 0s");
    expect(workedFor(125_400)).toBe("2m 5s");
  });
});

describe("tokensPerSecond", () => {
  it("measures the writing and leaves the pauses out", () => {
    let state = emptyTranscript;
    const write = (at: number) => {
      state = applyEvent(state, { type: "message", text: "x".repeat(40) }, at);
    };
    write(10_000);
    write(10_400);
    expect(tokensPerSecond(state.stream)).toBeNull();
    write(11_000);
    write(20_000);
    write(20_200);
    // 120 characters after the first piece of each run, over 1.2 s.
    expect(tokensPerSecond(state.stream)).toBe(25);
  });
});

describe("restored", () => {
  it("closes the turn that was running and drops its open permission", () => {
    const saved = JSON.stringify([
      { kind: "user", text: "go" },
      { kind: "turn", startedAt: 5 },
      { kind: "permission", id: 1, tool: {}, choices: [] },
    ]);

    expect(restored(saved)).toEqual({
      busy: false,
      items: [
        { kind: "user", text: "go" },
        { kind: "turn", startedAt: 5, endedAt: 5 },
      ],
    });
    expect(restored("not json").items).toEqual([]);
  });
});

it("workers started in one answer share a block", () => {
  const rows = chatRows([
    { kind: "user", text: "go" },
    { kind: "turn", startedAt: 0 },
    { kind: "worker", session: "a" },
    { kind: "assistant", text: "one more" },
    { kind: "worker", session: "b" },
    { kind: "user", text: "again" },
    { kind: "worker", session: "a" },
  ]);
  expect(rows.filter((row) => row.kind === "workers")).toEqual([
    { kind: "workers", sessions: ["a", "b"] },
    { kind: "workers", sessions: ["a"] },
  ]);
});

it("previews a reply without its markdown", () => {
  expect(plainLine("\n**Resumo** do `README`\nmais")).toBe("Resumo do README");
  expect(plainLine("## [Guia](a.md)")).toBe("Guia");
});

describe("changed files", () => {
  const edit = (id: string, path: string, status = "completed") => ({
    kind: "tool" as const,
    tool: {
      id,
      title: null,
      kind: "edit",
      status,
      diffs: [{ path, oldText: "a", newText: "b" }],
    },
  });

  it("shows edits where they happened, those in a row together", () => {
    const rows = chatRows([
      { kind: "turn", startedAt: 0 },
      edit("1", "a.ts"),
      edit("2", "a.ts"),
      { kind: "assistant", text: "now b" },
      edit("3", "b.ts"),
      edit("4", "c.ts", "failed"),
    ]);

    expect(rows.map((row) => row.kind)).toEqual([
      "turn",
      "changes",
      "assistant",
      "changes",
      "steps",
    ]);
    const first = rows[1];
    expect(first?.kind === "changes" && first.files).toMatchObject([
      { path: "a.ts", edits: [{}, {}] },
    ]);
  });
});

describe("background work", () => {
  it("counts workers and background tasks as the conversation working", () => {
    const busy = { items: [], busy: true };
    const idle = applyEvent(
      { items: [], busy: false },
      { type: "background", tasks: ["bun dev"] },
    );
    const workers = { w: { parent: "c" } };
    expect(chatActivity("c", { c: idle }, {})).toBe("working");
    expect(chatActivity("c", { w: busy }, workers)).toBe("working");
    expect(chatActivity("other", { w: busy }, workers)).toBeNull();
  });

  it("opens a turn the agent began by itself", () => {
    const state = applyEvent(
      { items: [], busy: false },
      { type: "turnStarted" },
      5,
    );
    expect(state).toEqual({
      items: [{ kind: "turn", startedAt: 5 }],
      busy: true,
    });
  });
});

describe("context usage", () => {
  it("keeps each change and survives the agent closing", () => {
    const usage = (used: number): ChatEvent => ({
      type: "usage",
      used,
      size: 100,
      cacheHit: null,
      categories: [],
    });
    let state = applyEvent(emptyTranscript, usage(10));
    state = applyEvent(state, usage(10));
    state = applyEvent(state, usage(4));
    state = applyEvent(state, { type: "closed" });
    expect(state.usage?.used).toBe(4);
    expect(state.usageHistory).toEqual([10, 4]);
  });
});

describe("a channel", () => {
  it("keeps each member's words under its own name", () => {
    const state = run(
      { type: "speaker", bot: "lead" },
      { type: "message", text: "Oi" },
      { type: "speaker", bot: "scout" },
      { type: "message", text: "Olá" },
    );
    expect(
      state.items.map((item) =>
        "bot" in item ? item.bot : "text" in item ? item.text : item.kind,
      ),
    ).toEqual(["lead", "Oi", "scout", "Olá"]);
  });
});

describe("a private message", () => {
  it("is only a mark: the words never show and are not retried", () => {
    const state = run({
      type: "private",
      bot: "scout",
      peer: "lead",
      sent: false,
    });
    const note = "Mensagem privada de outro bot (lead): segredo";
    const items = [...state.items, { kind: "user" as const, text: note }];
    expect(shownRows(items).map((row) => row.kind)).toEqual(["private"]);
    expect(retryable({ ...state, items, busy: false })).toBeUndefined();
  });

  it("names the two bots of a pair conversation", () => {
    expect(pairOf("dm.lead.scout")).toEqual(["lead", "scout"]);
    expect(pairOf("release")).toBeUndefined();
  });
});
