import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({ fetch: vi.fn(), refresh: vi.fn() }));

vi.mock("@/bindings", () => ({ commands: { fetchRemote: mocks.fetch } }));
vi.mock("@/changes/refresh-worktree-git", () => ({
  refreshWorktreeGit: mocks.refresh,
}));

import { fetchWorktreeGit } from "./use-remote-fetch";

beforeEach(() => {
  mocks.fetch.mockReset().mockResolvedValue({ status: "ok", data: null });
  mocks.refresh.mockReset().mockResolvedValue(undefined);
});

describe("Git network refresh", () => {
  it("shares an in-flight fetch for the same worktree, not across hosts", async () => {
    let resolve!: (value: unknown) => void;
    mocks.fetch.mockReturnValueOnce(new Promise((done) => (resolve = done)));

    const first = fetchWorktreeGit("lynx-ssh://first");
    expect(fetchWorktreeGit("lynx-ssh://first")).toBe(first);
    await fetchWorktreeGit("lynx-ssh://second");
    expect(mocks.refresh).toHaveBeenCalledExactlyOnceWith("lynx-ssh://second");

    resolve({ status: "ok", data: null });
    await first;
    expect(mocks.fetch.mock.calls).toEqual([
      ["lynx-ssh://first"],
      ["lynx-ssh://second"],
    ]);

    await fetchWorktreeGit("lynx-ssh://first");
    expect(mocks.fetch).toHaveBeenCalledTimes(3);
  });

  it("still reads branch state after a failed network request", async () => {
    mocks.fetch.mockRejectedValueOnce(new Error("offline"));
    await fetchWorktreeGit("lynx-ssh://offline");
    expect(mocks.refresh).toHaveBeenCalledExactlyOnceWith("lynx-ssh://offline");
  });
});
