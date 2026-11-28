import { describe, expect, it } from "vitest";

import { lineDiff } from "@/bots/artifacts/artifact-diff";

describe("lineDiff", () => {
  it("keeps every line when the texts are the same", () => {
    expect(lineDiff("a\nb", "a\nb")).toEqual([
      { kind: "same", text: "a" },
      { kind: "same", text: "b" },
    ]);
  });

  it("marks a changed line as removed then added, in reading order", () => {
    expect(lineDiff("um\ndois\ntrês", "um\nDOIS\ntrês")).toEqual([
      { kind: "same", text: "um" },
      { kind: "removed", text: "dois" },
      { kind: "added", text: "DOIS" },
      { kind: "same", text: "três" },
    ]);
  });

  it("finds a line added in the middle without marking its neighbours", () => {
    const lines = lineDiff("a\nc", "a\nb\nc");

    expect(lines.filter((line) => line.kind === "added")).toEqual([
      { kind: "added", text: "b" },
    ]);
    expect(lines.filter((line) => line.kind === "removed")).toEqual([]);
  });

  it("shows a text that was emptied as removed lines, and a new text as added", () => {
    expect(lineDiff("x\ny", "")).toEqual([
      { kind: "removed", text: "x" },
      { kind: "removed", text: "y" },
      { kind: "added", text: "" },
    ]);
  });

  it("does not compute a minimal diff for a very long pair, but still lists both sides", () => {
    const before = Array.from({ length: 2000 }, (_, index) => `a${index}`).join(
      "\n",
    );
    const after = Array.from({ length: 2000 }, (_, index) => `b${index}`).join(
      "\n",
    );

    const lines = lineDiff(before, after);

    expect(lines).toHaveLength(4000);
    expect(lines.slice(0, 2000).every((line) => line.kind === "removed")).toBe(
      true,
    );
    expect(lines.slice(2000).every((line) => line.kind === "added")).toBe(true);
  });
});
