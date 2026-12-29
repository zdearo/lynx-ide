import { describe, expect, it } from "vitest";

import { worktreeImagePath } from "./image-path";

describe("worktreeImagePath", () => {
  it("takes only files of the worktree", () => {
    expect(worktreeImagePath("/w", "./docs/a%20b.png")).toBe("docs/a b.png");
    expect(worktreeImagePath("/w", "/w/shot.png")).toBe("shot.png");
    expect(worktreeImagePath("/w", "/etc/a.png")).toBeNull();
    expect(worktreeImagePath("/w", "https://x.test/a.png")).toBeNull();
    expect(worktreeImagePath("/w", "")).toBeNull();
  });
});
