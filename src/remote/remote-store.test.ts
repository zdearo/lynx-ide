import { describe, expect, test, vi } from "vitest";

import {
  RemoteFileConflict,
  type Checkout,
  type FileEntry,
  type FileVersion,
  type Preview,
  type RemoteApi,
} from "@/remote/remote-contract";
import {
  checkoutHasDraft,
  checkoutOf,
  createRemoteStore,
  directoryKey,
  documentId,
  previewKey,
} from "@/remote/remote-store";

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

function file(content: string, revision = "base"): FileVersion {
  return { path: "app.ts", content, revision };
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
    openCheckout: vi.fn(async (id, path) => checkout(id, `${id}${path}`, path)),
    forgetCheckout: vi.fn(async () => {}),
    files: vi.fn(async () => []),
    read: vi.fn(async (id) => file(id)),
    save: vi.fn(async (_id, _path, _revision, text) => file(text, "written")),
    git: vi.fn(async () => []),
    diff: vi.fn(async () => ""),
    worktrees: vi.fn(async () => []),
    createWorktree: vi.fn(async (_id, path) => checkout("a", "new-tree", path)),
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

  test("a slow checkout is remembered but cannot hijack later checkout selection", async () => {
    const late = deferred<Checkout>();
    const open = vi
      .fn<RemoteApi["openCheckout"]>()
      .mockImplementationOnce(() => late.promise)
      .mockResolvedValueOnce(checkout("a", "chosen", "/new"));
    const { s } = await fixture({ openCheckout: open });
    const old = s().openCheckout("a", "/old");
    await s().openCheckout("a", "/new");
    s().selectHost("b");
    late.resolve(checkout("a", "old", "/old"));
    await old;
    expect(s().hostId).toBe("b");
    expect(checkoutOf(s(), "a")?.id).toBe("chosen");
    expect(s().checkouts.some((item) => item.id === "old")).toBe(true);
  });

  test("an explicitly created worktree becomes selected only if the user stayed there", async () => {
    const pending = deferred<Checkout>();
    const { s, api } = await fixture({
      createWorktree: vi
        .fn<RemoteApi["createWorktree"]>()
        .mockImplementationOnce(() => pending.promise)
        .mockResolvedValueOnce(checkout("a", "newer", "/trees/chosen")),
    });
    const leaving = s().createWorktree(
      "alpha",
      "/trees/planned",
      "feat/planned",
    );
    s().selectHost("b");
    s().selectHost("a");
    pending.resolve(checkout("a", "planned", "/trees/planned"));
    await leaving;
    expect(checkoutOf(s(), "a")?.id).toBe("alpha");
    expect(s().checkouts.some((item) => item.id === "planned")).toBe(true);
    await s().createWorktree("alpha", "/trees/chosen", "feat/chosen");
    expect(checkoutOf(s(), "a")?.id).toBe("newer");
    expect(api.createWorktree).toHaveBeenCalledWith(
      "alpha",
      "/trees/chosen",
      "feat/chosen",
    );
  });

  test("a late directory response does not change navigation or reopen stale contents", async () => {
    const first = deferred<FileEntry[]>();
    const files = vi
      .fn<RemoteApi["files"]>()
      .mockImplementationOnce(() => first.promise)
      .mockResolvedValue([{ name: "current", path: "current", kind: "file" }]);
    const { s } = await fixture({ files });
    const slow = s().listDirectory("alpha", "src");
    await s().listDirectory("alpha", "src");
    await s().listDirectory("alpha", "other");
    first.resolve([{ name: "stale", path: "stale", kind: "file" }]);
    await slow;
    expect(s().selection.alpha?.directory).toBe("other");
    expect(s().files[directoryKey("alpha", "src")]?.data?.[0]?.name).toBe(
      "current",
    );
  });
});

describe("Remote editor", () => {
  test("the same path on two hosts has independent drafts, revisions and selection", async () => {
    const { s, api } = await fixture();
    await s().openFile("alpha", "app.ts");
    s().typeFile("alpha", "app.ts", "desk edit");
    s().selectHost("b");
    await s().openFile("beta", "app.ts");
    s().typeFile("beta", "app.ts", "laptop edit");
    await s().saveFile("beta", "app.ts", "laptop edit");
    s().selectHost("a");
    await s().openFile("alpha", "app.ts");
    expect(s().documents[documentId("alpha", "app.ts")]?.data?.text).toBe(
      "desk edit",
    );
    expect(
      s().documents[documentId("beta", "app.ts")]?.data?.current.content,
    ).toBe("laptop edit");
    expect(api.save).toHaveBeenCalledExactlyOnceWith(
      "beta",
      "app.ts",
      "base",
      "laptop edit",
    );
    expect(checkoutHasDraft(s().documents, "alpha")).toBe(true);
    await s().forgetCheckout("alpha");
    expect(api.forgetCheckout).not.toHaveBeenCalled();
  });

  test("typing during a write leaves the newer text unsaved instead of dropping it", async () => {
    const pending = deferred<FileVersion>();
    const { s, api } = await fixture({ save: vi.fn(() => pending.promise) });
    await s().openFile("alpha", "app.ts");
    const writing = s().saveFile("alpha", "app.ts", "first edit");
    s().typeFile("alpha", "app.ts", "second edit");
    await s().saveFile("alpha", "app.ts", "second edit");
    pending.resolve(file("first edit", "after first save"));
    await writing;
    const doc = s().documents[documentId("alpha", "app.ts")]?.data;
    expect(doc?.current.revision).toBe("after first save");
    expect(doc?.text).toBe("second edit");
    expect(doc?.saving).toBe(false);
    expect(api.save).toHaveBeenCalledTimes(1);
  });

  test("a file conflict keeps the draft and never automatically overwrites the newer remote file", async () => {
    const save = vi
      .fn<RemoteApi["save"]>()
      .mockRejectedValue(new RemoteFileConflict("stale revision"));
    const read = vi
      .fn<RemoteApi["read"]>()
      .mockResolvedValueOnce(file("original"))
      .mockResolvedValueOnce(file("external edit", "new"));
    const { s } = await fixture({ save, read });
    await s().openFile("alpha", "app.ts");
    await s().saveFile("alpha", "app.ts", "my edit");
    await s().saveFile("alpha", "app.ts", "my edit");
    await s().compareFile("alpha", "app.ts");
    const doc = () => s().documents[documentId("alpha", "app.ts")]?.data;
    expect(doc()?.text).toBe("my edit");
    expect(doc()?.conflict).toEqual({
      phase: "ready",
      data: file("external edit", "new"),
    });
    expect(save).toHaveBeenCalledTimes(1);
    s().discardDraft("alpha", "app.ts");
    expect(doc()?.text).toBe("external edit");
    expect(doc()?.current.revision).toBe("new");
  });

  test("refreshing a clean file cannot replace a draft typed while the request ran", async () => {
    const pending = deferred<FileVersion>();
    const read = vi
      .fn<RemoteApi["read"]>()
      .mockResolvedValueOnce(file("original"))
      .mockImplementationOnce(() => pending.promise);
    const { s } = await fixture({ read });
    await s().openFile("alpha", "app.ts");
    const refresh = s().reloadFile("alpha", "app.ts");
    s().typeFile("alpha", "app.ts", "do not lose");
    pending.resolve(file("new remote", "latest"));
    await refresh;
    expect(s().documents[documentId("alpha", "app.ts")]?.data?.text).toBe(
      "do not lose",
    );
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
