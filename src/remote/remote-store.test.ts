import { describe, expect, test, vi } from "vitest";

import {
  type Checkout,
  type Preview,
  type RemoteApi,
} from "@/remote/remote-contract";
import { createRemoteStore, previewKey } from "@/remote/remote-store";

const hosts = [
  { id: "a", label: "Desk", alias: "desk" },
  { id: "b", label: "Laptop", alias: "laptop" },
];

function checkout(hostId: string, id: string, path = "/repo"): Checkout {
  return {
    id,
    hostId,
    checkout: { path, gitCommonDir: "/repo/.git", branch: "main", head: "abc" },
  };
}

function tunnel(
  hostId: string,
  id: string,
  localPort: number,
  state: Preview["state"] = "ready",
): Preview {
  return {
    id,
    hostId,
    localPort,
    remotePort: 5173,
    url: `http://127.0.0.1:${localPort}`,
    state,
    detail: null,
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((a, b) => {
    resolve = a;
    reject = b;
  });
  return { promise, resolve, reject };
}

async function fixture(override: Partial<RemoteApi> = {}) {
  const api: RemoteApi = {
    hosts: vi.fn(async () => hosts),
    saveHost: vi.fn(async (label, alias) => ({ id: alias, label, alias })),
    removeHost: vi.fn(async () => {}),
    probeHost: vi.fn(async () => {}),
    checkouts: vi.fn(async () => [
      checkout("a", "alpha"),
      checkout("b", "beta"),
    ]),
    startPreview: vi.fn(async (hostId) =>
      hostId === "a" ? tunnel("a", "a.1", 15173) : tunnel("b", "b.1", 25173),
    ),
    previews: vi.fn(async () => []),
    stopPreview: vi.fn(async () => {}),
    ...override,
  };
  const store = createRemoteStore(api);
  await store.getState().load();
  return { s: store.getState, api };
}

describe("Remote workspace identity", () => {
  test("a late health failure cannot replace a more recent health result or affect another host", async () => {
    const first = deferred<void>();
    const probe = vi
      .fn<RemoteApi["probeHost"]>()
      .mockImplementationOnce(() => first.promise)
      .mockResolvedValue(undefined);
    const { s } = await fixture({ probeHost: probe });
    const stale = s().probe("a");
    await s().probe("b");
    await s().probe("a");
    first.reject(new Error("stale"));
    await stale;
    expect(s().probes).toEqual({
      a: { phase: "reachable" },
      b: { phase: "reachable" },
    });
  });
});

describe("Remote port forwarding", () => {
  test("two hosts can both forward 5173 and the selected host cannot change the port target", async () => {
    const { s, api } = await fixture();
    await s().startPreview("a", 5173);
    s().selectHost("b");
    await s().startPreview("b", 5173);
    expect(s().previews[previewKey("a", 5173)]?.tunnel?.localPort).toBe(15173);
    expect(s().previews[previewKey("b", 5173)]?.tunnel?.localPort).toBe(25173);
    await s().stopPreview("a", 5173);
    expect(api.stopPreview).toHaveBeenCalledExactlyOnceWith("a.1");
    expect(s().previews[previewKey("a", 5173)]).toBeUndefined();
    expect(s().previews[previewKey("b", 5173)]?.phase).toBe("ready");
  });

  test("an asynchronous stop survives a stale in-flight server snapshot", async () => {
    const late = deferred<Preview[]>();
    const { s } = await fixture({ previews: vi.fn(() => late.promise) });
    await s().startPreview("a", 5173);
    const poll = s().refreshPreviews();
    await s().stopPreview("a", 5173);
    late.resolve([tunnel("a", "a.1", 15173)]);
    await poll;
    expect(s().previews[previewKey("a", 5173)]).toBeUndefined();
  });

  test("closing while a tunnel starts cleans up its exact late ID and does not reopen it", async () => {
    const started = deferred<Preview>();
    const startPreview = vi
      .fn<RemoteApi["startPreview"]>()
      .mockImplementationOnce(() => started.promise);
    const { s, api } = await fixture({ startPreview });
    const opening = s().startPreview("a", 5173);
    await s().stopPreview("a", 5173);
    expect(s().previews[previewKey("a", 5173)]?.phase).toBe("stopping");
    await s().startPreview("a", 5173);
    started.resolve(tunnel("a", "a.late", 15173));
    await opening;
    expect(startPreview).toHaveBeenCalledTimes(1);
    expect(api.stopPreview).toHaveBeenCalledExactlyOnceWith("a.late");
    expect(s().previews[previewKey("a", 5173)]).toBeUndefined();
  });

  test("an unavailable peer has no effect on the other host's active preview", async () => {
    const snapshot = vi
      .fn<RemoteApi["previews"]>()
      .mockResolvedValue([
        tunnel("a", "a.1", 15173, "disconnected"),
        tunnel("b", "b.1", 25173),
      ]);
    const { s, api } = await fixture({
      previews: snapshot,
      probeHost: vi.fn(async () => {
        throw new Error("offline");
      }),
    });
    await s().startPreview("a", 5173);
    await s().startPreview("b", 5173);
    await s().probe("a");
    await s().refreshPreviews();
    expect(s().probes.a?.phase).toBe("offline");
    expect(s().previews[previewKey("a", 5173)]?.phase).toBe("disconnected");
    expect(s().previews[previewKey("b", 5173)]?.phase).toBe("ready");
    expect(api.stopPreview).not.toHaveBeenCalled();
  });

  test("retry preserves the same browser origin, including during the IPC call", async () => {
    const alpha = tunnel("a", "a.running", 15173, "disconnected");
    const beta = tunnel("b", "b.running", 25173);
    const late = deferred<Preview[]>();
    const reconnect = deferred<Preview>();
    const previews = vi
      .fn<RemoteApi["previews"]>()
      .mockResolvedValueOnce([alpha, beta])
      .mockImplementationOnce(() => late.promise);
    const startPreview = vi
      .fn<RemoteApi["startPreview"]>()
      .mockImplementationOnce(() => reconnect.promise);
    const { s, api } = await fixture({ previews, startPreview });
    await s().refreshPreviews();
    const stale = s().refreshPreviews();
    const pending = s().startPreview("a", 5173);
    expect(s().previews[previewKey("a", 5173)]).toMatchObject({
      phase: "starting",
      tunnel: alpha,
    });
    reconnect.resolve({ ...alpha, state: "ready" });
    await pending;
    late.resolve([alpha, beta]);
    await stale;
    expect(startPreview).toHaveBeenCalledExactlyOnceWith("a", 5173);
    expect(s().previews[previewKey("a", 5173)]?.tunnel).toEqual({
      ...alpha,
      state: "ready",
    });
    expect(s().previews[previewKey("b", 5173)]?.tunnel?.id).toBe("b.running");
    expect(api.stopPreview).not.toHaveBeenCalled();
  });

  test("a failed retry retains its reservation and closing during retry releases it", async () => {
    const alpha = tunnel("a", "a.running", 15173, "disconnected");
    const reconnect = deferred<Preview>();
    const { s, api } = await fixture({
      previews: vi.fn(async () => [alpha]),
      startPreview: vi
        .fn<RemoteApi["startPreview"]>()
        .mockRejectedValueOnce(new Error("retry unavailable"))
        .mockImplementationOnce(() => reconnect.promise),
    });
    await s().refreshPreviews();
    await s().startPreview("a", 5173);
    expect(s().previews[previewKey("a", 5173)]).toMatchObject({
      phase: "disconnected",
      tunnel: alpha,
      error: "retry unavailable",
    });
    const pending = s().startPreview("a", 5173);
    await s().stopPreview("a", 5173);
    reconnect.reject(new Error("retry unavailable"));
    await pending;
    expect(api.stopPreview).toHaveBeenCalledExactlyOnceWith(alpha.id);
    expect(s().previews[previewKey("a", 5173)]).toBeUndefined();
  });
});
