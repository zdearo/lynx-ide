import { describe, expect, it, vi } from "vitest";

import { createWorktreeWatchQueue } from "@/watching/worktree-watch-queue";

describe("worktree watch requests", () => {
  it("does not let a slow earlier selection replace the latest watch", async () => {
    let finish!: () => void;
    const watch =
      vi.fn<(path: string | null, latest: () => boolean) => Promise<void>>();
    watch.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)));
    watch.mockResolvedValue(undefined);
    const request = createWorktreeWatchQueue(watch);

    const a = request("/a");
    await Promise.resolve();
    const b = request("/b");
    const returningA = request("/a");

    expect(watch.mock.calls.map(([path]) => path)).toEqual(["/a"]);
    expect(watch.mock.calls[0][1]()).toBe(false);
    finish();
    await Promise.all([a, b, returningA]);
    expect(watch.mock.calls.map(([path]) => path)).toEqual(["/a", "/a"]);
    expect(watch.mock.calls[1][1]()).toBe(true);
  });

  it("can watch again after a request fails", async () => {
    const watch = vi
      .fn()
      .mockRejectedValueOnce(new Error("unavailable"))
      .mockResolvedValue(undefined);
    const request = createWorktreeWatchQueue(watch);
    await expect(request("/a")).rejects.toThrow("unavailable");
    await request("/b");
    expect(watch.mock.calls.map(([path]) => path)).toEqual(["/a", "/b"]);
  });
});
