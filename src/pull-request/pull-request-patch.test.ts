import { describe, expect, it } from "vitest";

import { parsePatch } from "@/pull-request/pull-request-patch";

describe("parsePatch", () => {
  it("numbers context, removed and added lines on their own sides", () => {
    const rows = parsePatch("@@ -1,3 +1,4 @@\n a\n-b\n+c\n+d\n e");

    expect(rows.slice(1)).toEqual([
      { kind: "context", oldLine: 1, newLine: 1, text: "a" },
      { kind: "del", oldLine: 2, newLine: null, text: "b" },
      { kind: "add", oldLine: null, newLine: 2, text: "c" },
      { kind: "add", oldLine: null, newLine: 3, text: "d" },
      { kind: "context", oldLine: 3, newLine: 4, text: "e" },
    ]);
  });

  it("keeps the lines with no number and an empty context line", () => {
    const rows = parsePatch(
      "@@ -1,2 +1,2 @@\n \n-x\n\\ No newline at end of file\n+y\n\\ No newline at end of file\n",
    );

    expect(rows.map((row) => row.kind)).toEqual([
      "hunk",
      "context",
      "del",
      "note",
      "add",
      "note",
    ]);
    expect(rows[1]).toEqual({
      kind: "context",
      oldLine: 1,
      newLine: 1,
      text: "",
    });
  });

  it("has no rows for an empty patch, such as one GitHub gives a binary file", () => {
    expect(parsePatch("")).toEqual([]);
  });
});
