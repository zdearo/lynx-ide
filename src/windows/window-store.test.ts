import { beforeEach, describe, expect, it, vi } from "vitest";

import { workWindowContentKind } from "@/windows/work-window-content";
import {
  resetWindowStoreForTests,
  useWindowStore,
} from "@/windows/window-store";

describe("workWindowContentKind", () => {
  it("renders the workspace layout for scope claims", () => {
    expect(workWindowContentKind([{ kind: "workspace", id: "ws" }])).toEqual({
      kind: "workspace",
    });
    expect(workWindowContentKind([{ kind: "project", id: "p1" }])).toEqual({
      kind: "workspace",
    });
    expect(workWindowContentKind([{ kind: "worktree", id: "/p1" }])).toEqual({
      kind: "workspace",
    });
  });

  it("renders detached terminals or bots when there is no workspace claim", () => {
    expect(
      workWindowContentKind([
        { kind: "terminal", id: "a" },
        { kind: "terminal", id: "b" },
      ]),
    ).toEqual({ kind: "terminals", ids: ["a", "b"] });
    expect(workWindowContentKind([{ kind: "bot", id: "bot-1" }])).toEqual({
      kind: "bots",
      ids: ["bot-1"],
    });
  });

  it("is empty without claims", () => {
    expect(workWindowContentKind([])).toEqual({ kind: "empty" });
  });
});

const mocks = vi.hoisted(() => ({
  snapshot: vi.fn(),
  move: vi.fn(),
  focus: vi.fn(),
  ready: vi.fn(),
  release: vi.fn(),
  listen: vi.fn(),
  unlisten: vi.fn(),
}));

vi.mock("@/bindings", () => ({
  commands: {
    windowSnapshot: mocks.snapshot,
    windowMove: mocks.move,
    windowFocus: mocks.focus,
    windowReady: mocks.ready,
    windowRelease: mocks.release,
  },
  events: {
    lynxWindowsChanged: { listen: mocks.listen },
  },
}));

const snapshot = (claims: { kind: string; id: string }[]) => ({
  label: "main",
  windows: [
    { label: "main", number: 1, claims: [] },
    {
      label: "work-1",
      number: 2,
      claims,
    },
  ],
});

beforeEach(() => {
  // Stop the previous test's listener before resetting the mocks, so its cleanup call is not counted.
  resetWindowStoreForTests();
  vi.resetAllMocks();
  mocks.listen.mockResolvedValue(mocks.unlisten);
});

describe("window store", () => {
  it("bootstraps from the snapshot and remembers exact owners", async () => {
    const data = snapshot([
      { kind: "project", id: "p1" },
      { kind: "bot", id: "b1" },
    ]);
    mocks.snapshot.mockResolvedValue({ status: "ok", data });
    let emit: ((event: { payload: unknown }) => void) | undefined;
    mocks.listen.mockImplementation(
      async (handler: (event: { payload: unknown }) => void) => {
        emit = handler;
        return mocks.unlisten;
      },
    );

    await useWindowStore.getState().bootstrap();

    expect(useWindowStore.getState().bootstrapped).toBe(true);
    expect(useWindowStore.getState().label).toBe("main");
    expect(useWindowStore.getState().windows).toEqual(data.windows);
    expect(
      useWindowStore.getState().ownerOf({ kind: "project", id: "p1" }),
    ).toBe("work-1");
    expect(
      useWindowStore.getState().ownerOf({ kind: "project", id: "p2" }),
    ).toBe("main");

    const next = snapshot([{ kind: "project", id: "p2" }]);
    emit?.({ payload: next });
    expect(useWindowStore.getState().windows).toEqual(next.windows);
  });

  it("reports a failed snapshot instead of inventing a snapshot", async () => {
    mocks.snapshot.mockRejectedValue(new Error("window backend unavailable"));

    await expect(useWindowStore.getState().bootstrap()).rejects.toThrow(
      "window backend unavailable",
    );

    expect(mocks.unlisten).toHaveBeenCalledTimes(1);
    expect(useWindowStore.getState().bootstrapped).toBe(false);
    expect(useWindowStore.getState().ready).toBe(false);
    expect(useWindowStore.getState().windows).toEqual([]);
    expect(useWindowStore.getState().error).toBe("window backend unavailable");
  });

  it("moves a claim to a new window when target is omitted", async () => {
    const moved = snapshot([{ kind: "terminal", id: "s1" }]);
    mocks.snapshot.mockResolvedValue({ status: "ok", data: snapshot([]) });
    mocks.move.mockResolvedValue({ status: "ok", data: moved });
    await useWindowStore.getState().bootstrap();

    await useWindowStore.getState().move({ kind: "terminal", id: "s1" });

    expect(mocks.move).toHaveBeenCalledWith(
      { kind: "terminal", id: "s1" },
      null,
    );
    expect(useWindowStore.getState().windows).toEqual(moved.windows);
  });

  it("sends targetLabel when moving to an existing window", async () => {
    const moved = snapshot([]);
    mocks.move.mockResolvedValue({ status: "ok", data: moved });
    await useWindowStore
      .getState()
      .move({ kind: "worktree", id: "/p1" }, "main");

    expect(mocks.move).toHaveBeenCalledWith(
      { kind: "worktree", id: "/p1" },
      "main",
    );
  });

  it("propagates a refused move without changing the snapshot", async () => {
    mocks.snapshot.mockResolvedValue({ status: "ok", data: snapshot([]) });
    await useWindowStore.getState().bootstrap();
    mocks.move.mockResolvedValue({
      status: "error",
      error: { kind: "invalid", message: "destination busy" },
    });

    await expect(
      useWindowStore.getState().move({ kind: "bot", id: "b1" }, "work-1"),
    ).rejects.toThrow("destination busy");
    expect(useWindowStore.getState().windows).toHaveLength(2);
  });

  it("focuses windows and releases its claims", async () => {
    mocks.focus.mockResolvedValue({ status: "ok", data: null });
    const released = snapshot([]);
    mocks.release.mockResolvedValue({ status: "ok", data: released });
    mocks.ready.mockResolvedValue({ status: "ok", data: snapshot([]) });
    mocks.snapshot.mockResolvedValue({ status: "ok", data: snapshot([]) });

    await useWindowStore.getState().bootstrap();
    await useWindowStore.getState().focus("work-1");
    await useWindowStore.getState().markReady();
    await useWindowStore.getState().release();

    expect(mocks.focus).toHaveBeenCalledWith("work-1");
    expect(useWindowStore.getState().ready).toBe(true);
    expect(mocks.release).toHaveBeenCalledWith("main");
    expect(useWindowStore.getState().windows).toEqual(released.windows);
  });

  it("refuses to confirm readiness before bootstrap succeeds", async () => {
    await expect(useWindowStore.getState().markReady()).rejects.toThrow(
      "Window bootstrap has not completed",
    );

    expect(mocks.ready).not.toHaveBeenCalled();
    expect(useWindowStore.getState().ready).toBe(false);
    expect(useWindowStore.getState().error).toBe(
      "Window bootstrap has not completed",
    );
  });

  it("keeps ready false when confirmation fails and lets the caller retry", async () => {
    mocks.snapshot.mockResolvedValue({ status: "ok", data: snapshot([]) });
    mocks.ready
      .mockResolvedValueOnce({
        status: "error",
        error: { kind: "internal", message: "confirmation refused" },
      })
      .mockResolvedValueOnce({ status: "ok", data: snapshot([]) });
    await useWindowStore.getState().bootstrap();

    await expect(useWindowStore.getState().markReady()).rejects.toThrow(
      "confirmation refused",
    );
    expect(useWindowStore.getState().ready).toBe(false);
    expect(useWindowStore.getState().error).toBe("confirmation refused");

    await useWindowStore.getState().markReady();
    expect(useWindowStore.getState().ready).toBe(true);
    expect(useWindowStore.getState().error).toBeNull();
    expect(mocks.ready).toHaveBeenCalledTimes(2);
  });

  it("drops a failed bootstrap listener and retries cleanly", async () => {
    mocks.snapshot
      .mockRejectedValueOnce(new Error("snapshot failed"))
      .mockResolvedValueOnce({ status: "ok", data: snapshot([]) });

    await expect(useWindowStore.getState().bootstrap()).rejects.toThrow(
      "snapshot failed",
    );
    expect(mocks.unlisten).toHaveBeenCalledTimes(1);
    expect(useWindowStore.getState().bootstrapped).toBe(false);
    expect(useWindowStore.getState().ready).toBe(false);

    await useWindowStore.getState().bootstrap();
    expect(mocks.listen).toHaveBeenCalledTimes(2);
    expect(useWindowStore.getState().bootstrapped).toBe(true);
    expect(useWindowStore.getState().error).toBeNull();
  });

  it("keeps the receiver label when an event carries an empty label", async () => {
    let emit: ((event: { payload: unknown }) => void) | undefined;
    mocks.listen.mockImplementation(
      async (handler: (event: { payload: unknown }) => void) => {
        emit = handler;
        return mocks.unlisten;
      },
    );
    mocks.snapshot.mockResolvedValue({
      status: "ok",
      data: { label: "work-1", windows: snapshot([]).windows },
    });
    await useWindowStore.getState().bootstrap();
    expect(useWindowStore.getState().label).toBe("work-1");

    emit?.({ payload: { label: "", windows: snapshot([]).windows } });

    expect(useWindowStore.getState().label).toBe("work-1");
  });
});
