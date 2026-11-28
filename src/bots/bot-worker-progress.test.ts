import { describe, expect, it } from "vitest";

import {
  countProgress,
  mergeProgress,
  sortedProgress,
  type WorkerProgressRow,
} from "@/bots/bot-worker-progress";

const row = (
  memberId: string,
  state: WorkerProgressRow["state"],
): WorkerProgressRow => ({ memberId, role: memberId, state });

describe("sortedProgress", () => {
  it("puts what needs the person first and what is done last", () => {
    const sorted = sortedProgress([
      row("a", "done"),
      row("b", "running"),
      row("c", "turnEnded"),
      row("d", "needsYou"),
      row("e", "failed"),
    ]);

    expect(sorted.map((item) => item.memberId)).toEqual([
      "d",
      "c",
      "e",
      "b",
      "a",
    ]);
  });

  it("keeps the order the backend gave within one state", () => {
    const sorted = sortedProgress([
      row("first", "waiting"),
      row("second", "waiting"),
      row("third", "waiting"),
    ]);

    expect(sorted.map((item) => item.memberId)).toEqual([
      "first",
      "second",
      "third",
    ]);
  });

  it("does not change the rows it was given", () => {
    const rows = [row("a", "done"), row("b", "needsYou")];
    sortedProgress(rows);

    expect(rows.map((item) => item.memberId)).toEqual(["a", "b"]);
  });
});

describe("countProgress", () => {
  it("counts every state, with zero where none is", () => {
    expect(
      countProgress([
        row("a", "running"),
        row("b", "running"),
        row("c", "needsYou"),
      ]),
    ).toEqual({
      waiting: 0,
      running: 2,
      needsYou: 1,
      turnEnded: 0,
      done: 0,
      failed: 0,
      stopped: 0,
    });
  });
});

describe("mergeProgress", () => {
  it("lists a worker once, even when two origins name it", () => {
    const merged = mergeProgress([
      [row("a", "running"), row("b", "done")],
      [row("a", "needsYou")],
    ]);

    expect(merged).toEqual([row("a", "running"), row("b", "done")]);
  });

  it("is empty when no origin has a worker", () => {
    expect(mergeProgress([[], []])).toEqual([]);
  });
});
