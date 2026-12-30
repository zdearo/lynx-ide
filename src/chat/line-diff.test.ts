import { describe, expect, it } from "vitest";

import { diffLines } from "./line-diff";

const marks = (a: string, b: string) =>
  diffLines(a, b).map(
    ({ kind, text }) => ({ same: " ", add: "+", del: "-" })[kind] + text,
  );

describe("diffLines", () => {
  it("keeps what stayed, also in the middle", () => {
    expect(marks("a\nb\nc\nd\n", "a\nx\nc\ny\n")).toEqual([
      " a",
      "-b",
      "+x",
      " c",
      "-d",
      "+y",
    ]);
  });

  it("counts a new file as all added", () => {
    expect(marks("", "a\nb")).toEqual(["+a", "+b"]);
  });
});
