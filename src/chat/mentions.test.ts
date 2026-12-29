import { describe, expect, it } from "vitest";

import { mention, mentionAt } from "./mentions";

describe("mentions", () => {
  it("reads the word after @ and puts the file in its place", () => {
    expect(mentionAt("see @src/ap now", 11)).toEqual({
      start: 4,
      query: "src/ap",
    });
    expect(mentionAt("a@b.com", 7)).toBeNull();
    expect(mentionAt("@done ", 6)).toBeNull();
    expect(
      mention("see @src/ap now", { start: 4, query: "src/ap" }, "src/App.tsx"),
    ).toEqual({ text: "see @src/App.tsx  now", cursor: 17 });
  });
});
