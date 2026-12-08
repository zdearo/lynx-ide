import { describe, expect, it } from "vitest";

import { worktreesPathPreview } from "@/settings/worktrees-path-preview";

describe("worktree destination example", () => {
  it("shows an adjacent worktree folder when no root is configured", () => {
    expect(worktreesPathPreview("", null, false)).toBe(
      "…/lynx-ide-worktrees/my-feature",
    );
  });

  it("groups under the repository at an explicit root", () => {
    expect(worktreesPathPreview("/work/trees/", null, false)).toBe(
      "/work/trees/lynx-ide/my-feature",
    );
    expect(worktreesPathPreview("/", null, false)).toBe("/lynx-ide/my-feature");
    expect(worktreesPathPreview("C:\\trees\\", null, true)).toBe(
      "C:\\trees\\lynx-ide\\my-feature",
    );
    expect(worktreesPathPreview("\\\\server\\work\\", null, true)).toBe(
      "\\\\server\\work\\lynx-ide\\my-feature",
    );
  });

  it("expands the native home when known and keeps its shorthand otherwise", () => {
    expect(worktreesPathPreview("~/trees", "/home/dev", false)).toBe(
      "/home/dev/trees/lynx-ide/my-feature",
    );
    expect(worktreesPathPreview("~\\trees", "C:\\Users\\dev", true)).toBe(
      "C:\\Users\\dev\\trees\\lynx-ide\\my-feature",
    );
    expect(worktreesPathPreview("~", null, false)).toBe(
      "~/lynx-ide/my-feature",
    );
  });

  it("doesn't claim a destination for an invalid relative path", () => {
    expect(
      worktreesPathPreview("relative/folder", "/home/dev", false),
    ).toBeNull();
    expect(worktreesPathPreview("C:relative", null, true)).toBeNull();
    expect(worktreesPathPreview("~someone", "/home/dev", false)).toBeNull();
  });
});
