import { beforeEach, describe, expect, it, vi } from "vitest";

import { commands } from "@/bindings";
import {
  clearDetachedDocument,
  documentKey,
  resetDocument,
  setLiveDocument,
} from "@/editor/editor-documents";
import { captureEditorWorktreeSync } from "@/editor/editor-transfer";
import { resumeEditorWrites, useEditorStore } from "@/editor/editor-store";
import { ok } from "@/test-support";
import {
  afterSecondaryWindowReleaseFailedTransfer,
  afterSecondaryWindowReleaseTransfer,
  afterWindowMoveTransfer,
  afterWindowMoveFailedTransfer,
  beforeSecondaryWindowCloseTransfer,
  beforeWindowMoveTransfer,
  commitEditorReception,
  editorTransferSnapshotChanged,
  prepareEditorReception,
  receiveEditorTransferMessageForTests,
  resetEditorTransferForTests,
  rollbackEditorReception,
  setEditorTransferTransportForTests,
  type EditorTransferMessage,
  type EditorTransferTransport,
} from "@/windows/editor-transfer";
import {
  resetWindowStoreForTests,
  useWindowStore,
} from "@/windows/window-store";
import type { WindowClaim, WindowInfo } from "@/windows/window-types";

vi.mock("@/bindings", () => ({
  commands: {
    readFile: vi.fn(),
    readFileImage: vi.fn(),
    writeFile: vi.fn(),
    windowSnapshot: vi.fn(),
    windowMove: vi.fn(),
    windowFocus: vi.fn(),
    windowReady: vi.fn(),
    windowRelease: vi.fn(),
  },
  events: { lynxWindowsChanged: { listen: vi.fn() } },
}));

vi.mock("@/workspace/workspace-store", () => ({
  useWorkspaceStore: {
    getState: () => ({ repos: [], folders: [], worktrees: {} }),
  },
}));

const api = vi.mocked(commands);
const initialState = useEditorStore.getState();
const wt = "/work/window-editor-transfer";
const claim: WindowClaim = { kind: "worktree", id: wt };

function fakeTransport() {
  const sent: { target: string; message: EditorTransferMessage }[] = [];
  const broadcasted: EditorTransferMessage[] = [];
  const transport: EditorTransferTransport = {
    async send(target, message) {
      sent.push({ target, message });
    },
    async broadcast(message) {
      broadcasted.push(message);
    },
    async listen() {
      return () => {};
    },
  };
  return { transport, sent, broadcasted };
}

async function waitFor(check: () => boolean): Promise<void> {
  for (let index = 0; index < 100; index += 1) {
    if (check()) return;
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
  throw new Error("condition was not met");
}

function setWindows(label: string, windows: WindowInfo[]): void {
  useWindowStore.setState({ label, windows, bootstrapped: true, ready: true });
}

async function openDraft(): Promise<void> {
  api.readFile.mockResolvedValue(ok({ content: "base", hash: "h1" }));
  await useEditorStore.getState().open(wt, "a.ts");
  useEditorStore.getState().markDirty(wt, "a.ts");
  const key = documentKey(wt, "a.ts");
  setLiveDocument(key, () => ({
    text: "draft",
    position: {
      selection: { anchor: 1, head: 2 },
      scroll: { top: 30, left: 0 },
    },
  }));
}

beforeEach(() => {
  resetEditorTransferForTests();
  resetWindowStoreForTests();
  resumeEditorWrites([wt]);
  useEditorStore.setState(initialState, true);
  vi.resetAllMocks();
  api.readFile.mockResolvedValue(ok({ content: "base", hash: "h1" }));
  api.writeFile.mockResolvedValue(ok({ content: "draft", hash: "h2" }));
  clearDetachedDocument(documentKey(wt, "a.ts"));
  resetDocument(documentKey(wt, "a.ts"));
});

describe("move to an existing window", () => {
  it("waits for the destination, clears the source and does not write twice", async () => {
    const fake = fakeTransport();
    setEditorTransferTransportForTests(fake.transport);
    setWindows("main", [
      { label: "main", number: 1, claims: [] },
      { label: "work-1", number: 2, claims: [] },
    ]);
    await openDraft();

    const before = beforeWindowMoveTransfer(claim, "work-1", "main");
    await waitFor(() =>
      fake.sent.some((entry) => entry.message.kind === "offer"),
    );
    const offer = fake.sent.find((entry) => entry.message.kind === "offer");
    expect(offer?.target).toBe("work-1");
    expect(offer?.message.kind).toBe("offer");
    if (!offer || offer.message.kind !== "offer")
      throw new Error("missing offer");
    expect(offer.message.entries[0]?.files[0]).toMatchObject({
      text: "draft",
      dirty: true,
    });
    expect(await useEditorStore.getState().save(wt, "a.ts", "draft")).toBe(
      "saved",
    );
    expect(api.writeFile).not.toHaveBeenCalled();

    await receiveEditorTransferMessageForTests({
      kind: "applied",
      id: offer.message.id,
      from: "work-1",
      to: "main",
    });
    await before;

    const moved = await afterWindowMoveTransfer(claim, "work-1", "main", {
      label: "main",
      windows: [
        { label: "main", number: 1, claims: [] },
        { label: "work-1", number: 2, claims: [claim] },
      ],
    });

    expect(moved.windows[1]?.claims).toEqual([claim]);
    expect(useEditorStore.getState().files[wt]).toBeUndefined();
    expect(fake.sent.some((entry) => entry.message.kind === "done")).toBe(true);
    expect(api.writeFile).not.toHaveBeenCalled();
  });

  it("rolls the source back when the destination refuses", async () => {
    const fake = fakeTransport();
    setEditorTransferTransportForTests(fake.transport);
    setWindows("main", [
      { label: "main", number: 1, claims: [] },
      { label: "work-1", number: 2, claims: [] },
    ]);
    await openDraft();

    const before = beforeWindowMoveTransfer(claim, "work-1", "main");
    await waitFor(() =>
      fake.sent.some((entry) => entry.message.kind === "offer"),
    );
    const offer = fake.sent.find((entry) => entry.message.kind === "offer");
    if (!offer || offer.message.kind !== "offer")
      throw new Error("missing offer");
    await receiveEditorTransferMessageForTests({
      kind: "failed",
      id: offer.message.id,
      from: "work-1",
      to: "main",
      reason: "destination refused",
    });

    await expect(before).rejects.toThrow("destination refused");
    expect(useEditorStore.getState().files[wt]?.[0]).toMatchObject({
      path: "a.ts",
      dirty: true,
    });
    expect(fake.sent.some((entry) => entry.message.kind === "abort")).toBe(
      true,
    );
    await useEditorStore.getState().save(wt, "a.ts", "draft");
    expect(api.writeFile).toHaveBeenCalledTimes(1);
  });

  it("aborts a staged destination after a move failure", async () => {
    const fake = fakeTransport();
    setEditorTransferTransportForTests(fake.transport);
    setWindows("main", [
      { label: "main", number: 1, claims: [] },
      { label: "work-1", number: 2, claims: [] },
    ]);
    await openDraft();

    const before = beforeWindowMoveTransfer(claim, "work-1", "main");
    await waitFor(() =>
      fake.sent.some((entry) => entry.message.kind === "offer"),
    );
    const offer = fake.sent.find((entry) => entry.message.kind === "offer");
    if (!offer || offer.message.kind !== "offer")
      throw new Error("missing offer");
    await receiveEditorTransferMessageForTests({
      kind: "applied",
      id: offer.message.id,
      from: "work-1",
      to: "main",
    });
    await before;
    await afterWindowMoveFailedTransfer(claim, "work-1", "main");

    expect(fake.sent.some((entry) => entry.message.kind === "abort")).toBe(
      true,
    );
    expect(useEditorStore.getState().files[wt]).toHaveLength(1);
    await useEditorStore.getState().save(wt, "a.ts", "draft");
    expect(api.writeFile).toHaveBeenCalledTimes(1);
  });
});

describe("move to a new window", () => {
  it("answers a boot probe with a targeted offer", async () => {
    const fake = fakeTransport();
    setEditorTransferTransportForTests(fake.transport);
    setWindows("main", [{ label: "main", number: 1, claims: [] }]);
    await openDraft();

    await beforeWindowMoveTransfer(claim, null, "main");
    const moving = afterWindowMoveTransfer(claim, null, "main", {
      label: "main",
      windows: [
        { label: "main", number: 1, claims: [] },
        { label: "work-2", number: 2, claims: [] },
      ],
    });
    await waitFor(() =>
      fake.sent.some((entry) => entry.message.kind === "offer"),
    );
    await receiveEditorTransferMessageForTests({
      kind: "probe",
      from: "work-3",
      requestId: "unrelated",
    });
    expect(
      fake.sent.find((entry) => entry.target === "work-3")?.message,
    ).toMatchObject({ offers: [] });
    await receiveEditorTransferMessageForTests({
      kind: "probe",
      from: "work-2",
      requestId: "probe-1",
    });

    const reply = fake.sent.find(
      (entry) =>
        entry.message.kind === "probe-reply" && entry.target === "work-2",
    );
    expect(reply?.target).toBe("work-2");
    if (reply?.message.kind !== "probe-reply")
      throw new Error("missing probe reply");
    expect(reply.message.requestId).toBe("probe-1");
    expect(reply.message.offers).toHaveLength(1);
    expect(reply.message.offers[0]?.entries[0]?.files[0]?.text).toBe("draft");
    await receiveEditorTransferMessageForTests({
      kind: "failed",
      id: reply.message.offers[0]!.id,
      from: "work-2",
      to: "main",
      reason: "cancelled",
    });
    await expect(moving).rejects.toThrow("cancelled");
    await afterWindowMoveFailedTransfer(claim, null, "main");
  });

  it("keeps the source until the new window confirms readiness", async () => {
    const fake = fakeTransport();
    setEditorTransferTransportForTests(fake.transport);
    setWindows("main", [{ label: "main", number: 1, claims: [] }]);
    await openDraft();

    await beforeWindowMoveTransfer(claim, null, "main");
    const pending: WindowInfo[] = [
      { label: "main", number: 1, claims: [] },
      { label: "work-2", number: 2, claims: [] },
    ];
    const moving = afterWindowMoveTransfer(claim, null, "main", {
      label: "main",
      windows: pending,
    });
    await waitFor(() =>
      fake.sent.some(
        (entry) => entry.message.kind === "offer" && entry.target === "work-2",
      ),
    );
    const offer = fake.sent.find((entry) => entry.message.kind === "offer");
    if (!offer || offer.message.kind !== "offer")
      throw new Error("missing offer");
    await receiveEditorTransferMessageForTests({
      kind: "applied",
      id: offer.message.id,
      from: "work-2",
      to: "main",
    });
    const ready: WindowInfo[] = [
      { label: "main", number: 1, claims: [] },
      { label: "work-2", number: 2, claims: [claim] },
    ];
    await receiveEditorTransferMessageForTests({
      kind: "committed",
      id: offer.message.id,
      from: "work-2",
      to: "main",
      windows: ready,
    });
    const snapshot = await moving;

    expect(snapshot.label).toBe("main");
    expect(snapshot.windows).toEqual(ready);
    expect(useEditorStore.getState().files[wt]).toBeUndefined();
    expect(api.writeFile).not.toHaveBeenCalled();
  });

  it("rolls the source back when the new window never confirms", async () => {
    const fake = fakeTransport();
    setEditorTransferTransportForTests(fake.transport);
    setWindows("main", [{ label: "main", number: 1, claims: [] }]);
    await openDraft();

    await beforeWindowMoveTransfer(claim, null, "main");
    const moving = afterWindowMoveTransfer(claim, null, "main", {
      label: "main",
      windows: [
        { label: "main", number: 1, claims: [] },
        { label: "work-2", number: 2, claims: [] },
      ],
    });
    await waitFor(() =>
      fake.sent.some((entry) => entry.message.kind === "offer"),
    );
    const offer = fake.sent.find((entry) => entry.message.kind === "offer");
    if (!offer || offer.message.kind !== "offer")
      throw new Error("missing offer");
    await receiveEditorTransferMessageForTests({
      kind: "applied",
      id: offer.message.id,
      from: "work-2",
      to: "main",
    });
    editorTransferSnapshotChanged([
      { label: "main", number: 1, claims: [] },
      { label: "work-2", number: 2, claims: [claim] },
    ]);
    await receiveEditorTransferMessageForTests({
      kind: "failed",
      id: offer.message.id,
      from: "work-2",
      to: "main",
      reason: "window failed to start",
    });

    await expect(moving).rejects.toThrow("window failed to start");
    expect(useEditorStore.getState().files[wt]).toHaveLength(1);
    await useEditorStore.getState().save(wt, "a.ts", "draft");
    expect(api.writeFile).toHaveBeenCalledTimes(1);
  });
});

describe("new window reception", () => {
  it("applies an offer, rolls back on ready failure and commits on ready", async () => {
    const fake = fakeTransport();
    setEditorTransferTransportForTests(fake.transport);
    await openDraft();
    const entry = captureEditorWorktreeSync(wt);
    useEditorStore.setState({ files: {}, active: {} });
    resetDocument(documentKey(wt, "a.ts"));
    setWindows("work-2", [
      { label: "main", number: 1, claims: [] },
      { label: "work-2", number: 2, claims: [] },
    ]);
    await prepareEditorReception("work-2", []);

    await receiveEditorTransferMessageForTests({
      kind: "offer",
      id: "offer-1",
      from: "main",
      to: "work-2",
      claim,
      entries: [entry],
      requiresCommit: true,
    });

    expect(useEditorStore.getState().files[wt]?.[0]).toMatchObject({
      text: "draft",
      dirty: true,
    });
    expect(
      fake.sent.some(
        (sent) => sent.message.kind === "applied" && sent.target === "main",
      ),
    ).toBe(true);

    await rollbackEditorReception("work-2", "startup failed");

    expect(useEditorStore.getState().files[wt]).toBeUndefined();
    expect(
      fake.sent.some(
        (sent) => sent.message.kind === "failed" && sent.target === "main",
      ),
    ).toBe(true);

    await receiveEditorTransferMessageForTests({
      kind: "offer",
      id: "offer-2",
      from: "main",
      to: "work-2",
      claim,
      entries: [entry],
      requiresCommit: true,
    });
    const ready = {
      windows: [
        { label: "main", number: 1, claims: [] },
        { label: "work-2", number: 2, claims: [claim] },
      ],
    };
    await commitEditorReception("work-2", ready);

    const committed = fake.sent.find(
      (sent) => sent.message.kind === "committed",
    );
    expect(committed?.target).toBe("main");
    if (committed?.message.kind === "committed") {
      expect(committed.message.windows).toEqual(ready.windows);
    }
    expect(useEditorStore.getState().files[wt]?.[0]?.text).toBe("draft");
  });

  it("restores the target's previous state when an existing move is aborted", async () => {
    const fake = fakeTransport();
    setEditorTransferTransportForTests(fake.transport);
    setWindows("work-1", [
      { label: "main", number: 1, claims: [] },
      { label: "work-1", number: 2, claims: [] },
    ]);
    await prepareEditorReception("work-1", []);
    await openDraft();
    const entry = captureEditorWorktreeSync(wt);
    useEditorStore.setState({ files: {}, active: {} });
    resetDocument(documentKey(wt, "a.ts"));

    await receiveEditorTransferMessageForTests({
      kind: "offer",
      id: "offer-3",
      from: "main",
      to: "work-1",
      claim,
      entries: [entry],
      requiresCommit: false,
    });
    expect(useEditorStore.getState().files[wt]?.[0]?.text).toBe("draft");

    await receiveEditorTransferMessageForTests({
      kind: "abort",
      id: "offer-3",
      from: "main",
      to: "work-1",
    });

    expect(useEditorStore.getState().files[wt]).toBeUndefined();
  });
});

describe("secondary window close", () => {
  it("hands off the drafts, retries after a failed destination and clears the source", async () => {
    const fake = fakeTransport();
    setEditorTransferTransportForTests(fake.transport);
    setWindows("work-1", [
      { label: "main", number: 1, claims: [] },
      { label: "work-1", number: 2, claims: [claim] },
    ]);
    await openDraft();

    await beforeSecondaryWindowCloseTransfer("work-1");
    expect(useEditorStore.getState().files[wt]).toHaveLength(1);

    const released = {
      label: "work-1",
      windows: [
        { label: "main", number: 1, claims: [claim] },
        { label: "work-1", number: 2, claims: [] },
      ],
    };
    const first = afterSecondaryWindowReleaseTransfer("work-1", released);
    await waitFor(() =>
      fake.sent.some(
        (entry) => entry.message.kind === "offer" && entry.target === "main",
      ),
    );
    const firstOffer = fake.sent.find(
      (entry) => entry.message.kind === "offer",
    );
    if (!firstOffer || firstOffer.message.kind !== "offer")
      throw new Error("missing offer");
    await receiveEditorTransferMessageForTests({
      kind: "failed",
      id: firstOffer.message.id,
      from: "main",
      to: "work-1",
      reason: "main busy",
    });
    await expect(first).rejects.toThrow("main busy");
    await afterSecondaryWindowReleaseFailedTransfer("work-1");
    expect(useEditorStore.getState().files[wt]).toHaveLength(1);
    expect(await useEditorStore.getState().save(wt, "a.ts", "draft")).toBe(
      "saved",
    );
    expect(api.writeFile).not.toHaveBeenCalled();

    const offersBefore = fake.sent.filter(
      (entry) => entry.message.kind === "offer",
    ).length;
    const retry = afterSecondaryWindowReleaseTransfer("work-1", released);
    await waitFor(
      () =>
        fake.sent.filter((entry) => entry.message.kind === "offer").length >
        offersBefore,
    );
    const retryOffer = fake.sent
      .filter((entry) => entry.message.kind === "offer")
      .at(-1);
    if (!retryOffer || retryOffer.message.kind !== "offer")
      throw new Error("missing retry offer");
    await receiveEditorTransferMessageForTests({
      kind: "applied",
      id: retryOffer.message.id,
      from: "main",
      to: "work-1",
    });
    await retry;

    expect(useEditorStore.getState().files[wt]).toBeUndefined();
    expect(
      fake.sent.some(
        (entry) => entry.message.kind === "done" && entry.target === "main",
      ),
    ).toBe(true);
    expect(api.writeFile).not.toHaveBeenCalled();
  });

  it("resumes source writes when the release itself fails", async () => {
    const fake = fakeTransport();
    setEditorTransferTransportForTests(fake.transport);
    setWindows("work-1", [
      { label: "main", number: 1, claims: [] },
      { label: "work-1", number: 2, claims: [claim] },
    ]);
    await openDraft();

    await beforeSecondaryWindowCloseTransfer("work-1");
    await afterSecondaryWindowReleaseFailedTransfer("work-1");

    await useEditorStore.getState().save(wt, "a.ts", "draft");
    expect(api.writeFile).toHaveBeenCalledTimes(1);
    expect(useEditorStore.getState().files[wt]).toHaveLength(1);
  });
});
