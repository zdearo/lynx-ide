import { describe, expect, it } from "vitest";

import { byOrder, movedTo } from "./sidebar-view-store";

describe("manual order", () => {
  it("moves an item to another's place, both ways", () => {
    expect(movedTo(["a", "b", "c"], "c", "a")).toEqual(["c", "a", "b"]);
    expect(movedTo(["a", "b", "c"], "a", "c")).toEqual(["b", "c", "a"]);
    expect(movedTo(["a", "b"], "x", "a")).toEqual(["a", "b"]);
  });

  it("keeps what was never ordered after the rest, as it came", () => {
    expect(byOrder(["new", "a", "other", "b"], ["b", "a"], (id) => id)).toEqual(
      ["b", "a", "new", "other"],
    );
  });
});
