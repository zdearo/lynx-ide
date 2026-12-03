import { beforeEach, describe, expect, it, vi } from "vitest";

const spies = vi.hoisted(() => ({
  receive: vi.fn(),
  refresh: vi.fn<(path: string) => Promise<void>>(),
}));

vi.mock("@/changes/changes-store", () => ({
  useChangesStore: { getState: () => ({ receive: spies.receive }) },
}));
vi.mock("@/changes/refresh-worktree-git", () => ({
  refreshWorktreeBranch: spies.refresh,
}));

import { applyChangesVersion } from "@/changes/apply-changes-version";

const change = (git: boolean) => ({
  worktreePath: "/a",
  version: 2,
  files: [],
  git,
});

beforeEach(() => {
  spies.receive.mockReset();
  spies.refresh.mockReset().mockResolvedValue();
});

describe("applyChangesVersion", () => {
  it("takes the version and leaves the branch alone when HEAD did not move", () => {
    applyChangesVersion(change(false));

    expect(spies.receive).toHaveBeenCalledWith(change(false));
    expect(spies.refresh).not.toHaveBeenCalled();
  });

  it("reads the branch and the commits again when HEAD moved", () => {
    applyChangesVersion(change(true));

    expect(spies.receive).toHaveBeenCalledWith(change(true));
    expect(spies.refresh).toHaveBeenCalledWith("/a");
  });
});
