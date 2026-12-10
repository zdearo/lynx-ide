import { describe, expect, it, vi } from "vitest";

import type { Checkout } from "@/remote/remote-contract";
import {
  createRemoteProjectState,
  type RemoteProjectRequest,
} from "@/remote/remote-project-state";

const request: RemoteProjectRequest = {
  kind: "worktree",
  repoId: "source",
  hostId: "builder",
  name: "feat/remote",
  base: "origin/main",
};

const checkout: Checkout = {
  id: "new",
  hostId: "builder",
  linkedRepoId: "source",
  checkout: {
    path: "/workspaces/feat-remote",
    gitCommonDir: "/workspaces/git",
    branch: "feat/remote",
    head: "abc",
  },
};

describe("Background remote project preparation", () => {
  it("runs one operation and stays pending until the worktree is published", async () => {
    let complete!: (entry: Checkout) => void;
    const run = vi.fn(
      () =>
        new Promise<Checkout>((resolve) => {
          complete = resolve;
        }),
    );
    let published!: (value: boolean) => void;
    const record = vi.fn(
      () =>
        new Promise<boolean>((resolve) => {
          published = resolve;
        }),
    );
    const state = createRemoteProjectState(run, record);
    state.getState().start(request);
    state.getState().start({ ...request });
    expect(state.getState().tasks).toHaveLength(1);
    expect(state.getState().tasks[0].status).toBe("preparing");
    await vi.waitFor(() =>
      expect(run).toHaveBeenCalledExactlyOnceWith(request),
    );
    complete(checkout);
    await vi.waitFor(() =>
      expect(record).toHaveBeenCalledExactlyOnceWith(checkout, request),
    );
    expect(state.getState().tasks[0].status).toBe("preparing");
    published(true);
    await vi.waitFor(() => expect(state.getState().tasks).toHaveLength(0));
  });

  it("keeps a failure next to its task and retries that exact request", async () => {
    const run = vi
      .fn<(request: RemoteProjectRequest) => Promise<Checkout>>()
      .mockRejectedValueOnce(new Error("No published branch"))
      .mockResolvedValueOnce(checkout);
    const record = vi.fn(() => true);
    const state = createRemoteProjectState(run, record);
    state.getState().start(request);
    await vi.waitFor(() =>
      expect(state.getState().tasks[0].error).toBe("No published branch"),
    );
    expect(record).not.toHaveBeenCalled();
    state.getState().retry(state.getState().tasks[0].id);
    await vi.waitFor(() => expect(state.getState().tasks).toHaveLength(0));
    expect(run.mock.calls).toEqual([[request], [request]]);
    expect(record).toHaveBeenCalledExactlyOnceWith(checkout, request);
  });

  it("does not store a result returned for another SSH host", async () => {
    const record = vi.fn(() => true);
    const state = createRemoteProjectState(
      async () => ({ ...checkout, hostId: "wrong" }),
      record,
    );
    state.getState().start(request);
    await vi.waitFor(() =>
      expect(state.getState().tasks[0].status).toBe("failed"),
    );
    expect(record).not.toHaveBeenCalled();
  });
});
