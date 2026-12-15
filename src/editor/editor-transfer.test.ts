import { beforeEach, describe, expect, it, vi } from "vitest";
import type { EditorView } from "@codemirror/view";

import { commands } from "@/bindings";
import {
  autosaveSlot,
  clearDetachedDocument,
  documentKey,
  rememberDocumentPosition,
  resetDocument,
  setLiveDocument,
  takeAutosaveRequest,
  takeDocumentPosition,
} from "@/editor/editor-documents";
import {
  applyEditorWorktrees,
  captureEditorWorktreeSync,
  discardEditorWorktrees,
  quiesceAndCaptureEditorWorktrees,
  resumeEditorWorktrees,
  restoreEditorWorktrees,
} from "@/editor/editor-transfer";
import { useEditorStore, resumeEditorWrites } from "@/editor/editor-store";
import { failure, ok } from "@/test-support";

vi.mock("@/bindings", () => ({
  commands: { readFile: vi.fn(), readFileImage: vi.fn(), writeFile: vi.fn() },
}));

const api = vi.mocked(commands);
const initialState = useEditorStore.getState();
const wt = "/work/editor-transfer";

beforeEach(() => {
  vi.useRealTimers();
  vi.resetAllMocks();
  resumeEditorWrites([wt]);
  useEditorStore.setState(initialState, true);
  clearDetachedDocument(documentKey(wt, "a.ts"));
  clearDetachedDocument(documentKey(wt, "b.ts"));
  clearDetachedDocument(documentKey(wt, "c.ts"));
  clearDetachedDocument(documentKey(wt, "keep.ts"));
  resetDocument(documentKey(wt, "a.ts"));
  resetDocument(documentKey(wt, "b.ts"));
  resetDocument(documentKey(wt, "c.ts"));
  resetDocument(documentKey(wt, "keep.ts"));
  api.readFile.mockResolvedValue(ok({ content: "base", hash: "h1" }));
});

const fileOf = (path: string) =>
  useEditorStore.getState().files[wt]?.find((file) => file.path === path);

describe("capture", () => {
  it("keeps unsaved text, position, tabs, active tab and conflict", async () => {
    await useEditorStore.getState().open(wt, "a.ts");
    useEditorStore.getState().markDirty(wt, "a.ts");
    api.writeFile.mockResolvedValue(failure("fileChanged", "changed"));
    await useEditorStore.getState().save(wt, "a.ts", "draft");
    expect(fileOf("a.ts")).toMatchObject({ conflict: true, dirty: true });

    const key = documentKey(wt, "a.ts");
    setLiveDocument(key, () => ({
      text: "draft with edits",
      position: {
        selection: { anchor: 2, head: 5 },
        scroll: { top: 120, left: 4 },
      },
    }));

    const [entry] = await quiesceAndCaptureEditorWorktrees([wt]);

    expect(entry.worktreePath).toBe(wt);
    expect(entry.active).toBe("a.ts");
    expect(entry.files).toHaveLength(1);
    expect(entry.files[0]).toMatchObject({
      path: "a.ts",
      text: "draft with edits",
      dirty: true,
      conflict: true,
      saving: false,
      hash: "h1",
    });
    expect(entry.documents["a.ts"]).toEqual({
      text: "draft with edits",
      position: {
        selection: { anchor: 2, head: 5 },
        scroll: { top: 120, left: 4 },
      },
    });
  });

  it("cancels a pending autosave instead of writing it", async () => {
    vi.useFakeTimers();
    await useEditorStore.getState().open(wt, "b.ts");
    const key = documentKey(wt, "b.ts");
    const slot = autosaveSlot(key);
    const write = vi.fn();
    slot.save = write;
    slot.view = {
      state: { doc: { toString: () => "draft" } },
    } as unknown as EditorView;
    slot.timer = setTimeout(() => write("draft"), 20);

    const capture = quiesceAndCaptureEditorWorktrees([wt]);
    await vi.advanceTimersByTimeAsync(50);
    const [entry] = await capture;

    expect(write).not.toHaveBeenCalled();
    expect(entry.files[0]?.path).toBe("b.ts");
    expect(entry.files[0]?.text).toBe("base");
  });

  it("waits for an in-flight save and blocks new writes while moving", async () => {
    await useEditorStore.getState().open(wt, "c.ts");
    useEditorStore.getState().markDirty(wt, "c.ts");
    let finish: (value: unknown) => void = () => {};
    api.writeFile.mockReturnValue(
      new Promise((resolve) => {
        finish = resolve;
      }) as unknown as ReturnType<typeof commands.writeFile>,
    );

    const saving = useEditorStore.getState().save(wt, "c.ts", "saved text");
    const capture = quiesceAndCaptureEditorWorktrees([wt]);
    expect(api.writeFile).toHaveBeenCalledTimes(1);
    await useEditorStore.getState().save(wt, "c.ts", "blocked text");
    expect(api.writeFile).toHaveBeenCalledTimes(1);

    finish(ok({ content: "saved text", hash: "h2" }));
    await saving;
    const [entry] = await capture;

    expect(entry.files[0]).toMatchObject({
      path: "c.ts",
      text: "saved text",
      hash: "h2",
      dirty: false,
      saving: false,
    });
    expect(api.writeFile).toHaveBeenCalledTimes(1);
  });

  it("keeps text typed during an in-flight save dirty", async () => {
    await useEditorStore.getState().open(wt, "c.ts");
    useEditorStore.getState().markDirty(wt, "c.ts");
    let finish: (value: unknown) => void = () => {};
    api.writeFile.mockReturnValue(
      new Promise((resolve) => {
        finish = resolve;
      }) as unknown as ReturnType<typeof commands.writeFile>,
    );
    const saving = useEditorStore.getState().save(wt, "c.ts", "version one");
    const capture = quiesceAndCaptureEditorWorktrees([wt]);
    setLiveDocument(documentKey(wt, "c.ts"), () => ({
      text: "version two",
      position: { selection: null, scroll: null },
    }));
    finish(ok({ content: "version one", hash: "h2" }));
    await saving;
    const [entry] = await capture;

    expect(entry.files[0]).toMatchObject({
      text: "version two",
      dirty: true,
      hash: "h2",
      saving: false,
    });
    expect(entry.documents["c.ts"]?.text).toBe("version two");
  });

  it("resumes a dirty draft after rollback", async () => {
    vi.useFakeTimers();
    await useEditorStore.getState().open(wt, "a.ts");
    useEditorStore.getState().markDirty(wt, "a.ts");
    const key = documentKey(wt, "a.ts");
    const slot = autosaveSlot(key);
    const write = vi.fn();
    slot.save = write;
    slot.view = {
      state: { doc: { toString: () => "draft" } },
    } as unknown as EditorView;

    await quiesceAndCaptureEditorWorktrees([wt]);
    resumeEditorWorktrees([wt]);
    await vi.advanceTimersByTimeAsync(1100);

    expect(write).toHaveBeenCalledWith("draft");
  });
});

describe("apply and restore", () => {
  it("restores tabs, draft, position, conflict and autosave in the destination", async () => {
    await useEditorStore.getState().open(wt, "a.ts");
    useEditorStore.getState().markDirty(wt, "a.ts");
    api.writeFile.mockResolvedValue(failure("fileChanged", "changed"));
    await useEditorStore.getState().save(wt, "a.ts", "mine");
    const key = documentKey(wt, "a.ts");
    setLiveDocument(key, () => ({
      text: "my draft",
      position: {
        selection: { anchor: 0, head: 3 },
        scroll: { top: 25, left: 0 },
      },
    }));
    const [entry] = await quiesceAndCaptureEditorWorktrees([wt]);
    const draft = captureEditorWorktreeSync(wt);

    useEditorStore.setState({ files: {}, active: {} });
    resetDocument(key);

    const previous = applyEditorWorktrees([entry]);

    expect(previous[0]?.files).toEqual([]);
    expect(fileOf("a.ts")).toMatchObject({
      text: "my draft",
      dirty: true,
      conflict: true,
      saving: false,
    });
    expect(useEditorStore.getState().active[wt]).toBe("a.ts");
    expect(takeDocumentPosition(key)).toEqual({
      selection: { anchor: 0, head: 3 },
      scroll: { top: 25, left: 0 },
    });
    expect(takeAutosaveRequest(key)).toBe(false);
    expect(draft.documents["a.ts"]?.text).toBe("my draft");
  });

  it("requests autosave for a clean conflict-free draft and keeps the diff text", async () => {
    await useEditorStore.getState().open(wt, "a.ts");
    useEditorStore.getState().markDirty(wt, "a.ts");
    const key = documentKey(wt, "a.ts");
    setLiveDocument(key, () => ({
      text: "unsaved",
      position: { selection: null, scroll: null },
    }));
    const [entry] = await quiesceAndCaptureEditorWorktrees([wt]);
    useEditorStore.setState({ files: {}, active: {} });
    resetDocument(key);

    applyEditorWorktrees([entry]);

    expect(fileOf("a.ts")?.dirty).toBe(true);
    expect(takeAutosaveRequest(key)).toBe(true);
  });

  it("puts the previous destination tabs back on rollback", async () => {
    await useEditorStore.getState().open(wt, "keep.ts");
    const previous = [captureEditorWorktreeSync(wt)];
    const incoming = captureEditorWorktreeSync(wt);
    incoming.files = [
      { ...incoming.files[0], path: "new.ts", name: "new.ts", text: "new" },
    ];
    incoming.active = "new.ts";
    incoming.documents = { "new.ts": incoming.documents["keep.ts"] };

    applyEditorWorktrees([incoming]);
    expect(fileOf("new.ts")).toBeDefined();
    expect(fileOf("keep.ts")).toBeUndefined();

    restoreEditorWorktrees(previous);

    expect(fileOf("keep.ts")).toBeDefined();
    expect(fileOf("new.ts")).toBeUndefined();
  });

  it("drops source tabs and writes after a successful handoff", async () => {
    await useEditorStore.getState().open(wt, "a.ts");
    useEditorStore.getState().markDirty(wt, "a.ts");
    const key = documentKey(wt, "a.ts");
    setLiveDocument(key, () => ({
      text: "draft",
      position: { selection: null, scroll: null },
    }));
    const [entry] = await quiesceAndCaptureEditorWorktrees([wt]);

    discardEditorWorktrees([entry.worktreePath]);

    expect(useEditorStore.getState().files[wt]).toBeUndefined();
    expect(useEditorStore.getState().active[wt]).toBeUndefined();
    expect(await useEditorStore.getState().save(wt, "a.ts", "draft")).toBe(
      "saved",
    );
    expect(api.writeFile).not.toHaveBeenCalled();
  });

  it("does not restore a position when a new position is not provided", () => {
    const key = documentKey(wt, "a.ts");
    rememberDocumentPosition(key, {
      selection: { anchor: 1, head: 1 },
      scroll: { top: 0, left: 0 },
    });
    expect(takeDocumentPosition(key)).toEqual({
      selection: { anchor: 1, head: 1 },
      scroll: { top: 0, left: 0 },
    });
    expect(takeDocumentPosition(key)).toBeUndefined();
  });
});
