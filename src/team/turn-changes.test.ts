import { describe, expect, it } from "vitest";

import {
  countTurnKinds,
  opensInChanges,
  type TurnFile,
} from "@/team/turn-changes";

describe("opensInChanges", () => {
  it("opens only the files that still differ from HEAD", () => {
    expect(opensInChanges("added")).toBe(true);
    expect(opensInChanges("modified")).toBe(true);
    expect(opensInChanges("staged")).toBe(true);
    expect(opensInChanges("deleted")).toBe(false);
    expect(opensInChanges("committed")).toBe(false);
    expect(opensInChanges("reverted")).toBe(false);
  });
});

describe("countTurnKinds", () => {
  it("counts every kind, with zero where the turn had none", () => {
    const files: TurnFile[] = [
      { path: "a.md", originalPath: null, kind: "modified" },
      { path: "b.md", originalPath: null, kind: "added" },
      { path: "c.md", originalPath: null, kind: "modified" },
    ];

    expect(countTurnKinds(files)).toEqual({
      added: 1,
      modified: 2,
      staged: 0,
      deleted: 0,
      committed: 0,
      reverted: 0,
    });
  });
});
