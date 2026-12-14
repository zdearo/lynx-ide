import type { DiffSource } from "@/bindings";
import {
  AUTOSAVE_DELAY_MS,
  detachDocument,
  documentKey,
  getDocument,
  liveDocumentState,
  rememberDocumentPosition,
  rememberTransferredText,
  requestDocumentAutosave,
  resetDocument,
  resumeAutosave,
  suspendAutosave,
  type EditorDocumentPosition,
} from "@/editor/editor-documents";
import {
  resumeEditorWrites,
  suspendEditorWrites,
  useEditorStore,
  waitForEditorSaves,
  type OpenFile,
} from "@/editor/editor-store";

export interface EditorDocumentTransfer {
  text: string;
  position: EditorDocumentPosition;
}

export interface EditorWorktreeTransfer {
  worktreePath: string;
  files: OpenFile[];
  active: string | null;
  documents: Record<string, EditorDocumentTransfer>;
}

const DIFF_KINDS = new Set(["head", "staged", "unstaged", "base", "commit"]);
const CHANGE_SECTIONS = new Set([
  "conflicts",
  "staged",
  "changes",
  "untracked",
]);

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isDiffSource(value: unknown): value is DiffSource {
  if (!isRecord(value) || typeof value.kind !== "string") return false;
  if (!DIFF_KINDS.has(value.kind)) return false;
  return value.kind !== "commit" || typeof value.hash === "string";
}

function isEditorSelection(value: unknown): boolean {
  return (
    isRecord(value) &&
    typeof value.anchor === "number" &&
    Number.isFinite(value.anchor) &&
    typeof value.head === "number" &&
    Number.isFinite(value.head)
  );
}

function isEditorScroll(value: unknown): boolean {
  return (
    isRecord(value) &&
    typeof value.top === "number" &&
    Number.isFinite(value.top) &&
    typeof value.left === "number" &&
    Number.isFinite(value.left)
  );
}

function isDocumentPosition(value: unknown): value is EditorDocumentPosition {
  if (!isRecord(value)) return false;
  const { selection, scroll } = value;
  return (
    (selection === null || isEditorSelection(selection)) &&
    (scroll === null || isEditorScroll(scroll))
  );
}

function normalizePosition(value: unknown): EditorDocumentPosition {
  if (!isDocumentPosition(value)) return { selection: null, scroll: null };
  return {
    selection: value.selection
      ? { anchor: value.selection.anchor, head: value.selection.head }
      : null,
    scroll: value.scroll
      ? { top: value.scroll.top, left: value.scroll.left }
      : null,
  };
}

function isOpenFile(value: unknown): value is OpenFile {
  if (!isRecord(value)) return false;
  if (typeof value.path !== "string" || value.path.length === 0) return false;
  if (typeof value.name !== "string") return false;
  if (typeof value.preview !== "boolean") return false;
  if (value.view !== "edit" && value.view !== "diff") return false;
  if (value.originalPath !== null && typeof value.originalPath !== "string")
    return false;
  if (!isDiffSource(value.diffSource)) return false;
  if (
    value.changeSection !== null &&
    (typeof value.changeSection !== "string" ||
      !CHANGE_SECTIONS.has(value.changeSection))
  )
    return false;
  if (value.commit !== null) {
    if (
      !isRecord(value.commit) ||
      typeof value.commit.hash !== "string" ||
      typeof value.commit.path !== "string"
    )
      return false;
  }
  if (
    value.status !== "loading" &&
    value.status !== "ready" &&
    value.status !== "error"
  )
    return false;
  if (value.imageUrl !== null && typeof value.imageUrl !== "string")
    return false;
  if (typeof value.text !== "string") return false;
  if (value.hash !== null && typeof value.hash !== "string") return false;
  if (typeof value.dirty !== "boolean") return false;
  if (typeof value.saving !== "boolean") return false;
  if (typeof value.conflict !== "boolean") return false;
  if (typeof value.revision !== "number" || !Number.isFinite(value.revision))
    return false;
  if (value.error !== null && typeof value.error !== "string") return false;
  if (value.errorKind !== null && typeof value.errorKind !== "string")
    return false;
  if (value.reviewPath !== undefined && typeof value.reviewPath !== "string")
    return false;
  return true;
}

function cloneFile(file: OpenFile): OpenFile {
  return {
    ...file,
    diffSource: { ...file.diffSource },
    commit: file.commit ? { ...file.commit } : null,
  };
}

function clonePosition(
  position: EditorDocumentPosition,
): EditorDocumentPosition {
  return {
    selection: position.selection ? { ...position.selection } : null,
    scroll: position.scroll ? { ...position.scroll } : null,
  };
}

/** Validates and clones transferred entries from another app window. */
export function normalizeEditorWorktreeTransfers(
  value: unknown,
): EditorWorktreeTransfer[] | null {
  if (!Array.isArray(value)) return null;
  const result: EditorWorktreeTransfer[] = [];
  for (const entry of value) {
    if (!isRecord(entry)) return null;
    if (typeof entry.worktreePath !== "string" || !entry.worktreePath)
      return null;
    if (
      entry.active !== null &&
      (typeof entry.active !== "string" || !entry.active)
    )
      return null;
    const fileValues = entry.files;
    if (!Array.isArray(fileValues) || !fileValues.every(isOpenFile))
      return null;
    const documentValues = entry.documents;
    if (!isRecord(documentValues)) return null;
    const documents: Record<string, EditorDocumentTransfer> = {};
    for (const [path, document] of Object.entries(documentValues)) {
      if (!isRecord(document) || typeof document.text !== "string") return null;
      documents[path] = {
        text: document.text,
        position: normalizePosition(document.position),
      };
    }
    result.push({
      worktreePath: entry.worktreePath,
      files: fileValues.map(cloneFile),
      active: entry.active,
      documents,
    });
  }
  return result;
}

function capturesDocument(file: OpenFile): boolean {
  return (
    file.imageUrl === null &&
    file.commit === null &&
    file.reviewPath === undefined
  );
}

function captureDocumentState(
  key: string,
  file: OpenFile,
): EditorDocumentTransfer | null {
  const live = liveDocumentState(key);
  if (live) return { text: live.text, position: clonePosition(live.position) };
  const kept = getDocument(key);
  if (kept?.revision === file.revision) {
    return {
      text: kept.state.doc.toString(),
      position: kept.position
        ? clonePosition(kept.position)
        : {
            selection: {
              anchor: kept.state.selection.main.anchor,
              head: kept.state.selection.main.head,
            },
            scroll: null,
          },
    };
  }
  if (file.status !== "ready") return null;
  return {
    text: file.text,
    position: { selection: null, scroll: null },
  };
}

/** Captures one worktree's editor state without changing its timers or writes. */
export function captureEditorWorktreeSync(
  worktreePath: string,
): EditorWorktreeTransfer {
  const state = useEditorStore.getState();
  const files = state.files[worktreePath] ?? [];
  const documents: Record<string, EditorDocumentTransfer> = {};
  const captured = files.map((file) => {
    const cloned = cloneFile(file);
    if (capturesDocument(file)) {
      const key = documentKey(worktreePath, file.path);
      const document = captureDocumentState(key, file);
      if (document) {
        // An in-flight save may have cleared dirty after newer text was typed.
        if (document.text !== file.text) cloned.dirty = true;
        cloned.text = document.text;
        documents[file.path] = document;
      }
    }
    cloned.saving = false;
    return cloned;
  });
  return {
    worktreePath,
    files: captured,
    active: state.active[worktreePath] ?? null,
    documents,
  };
}

export function captureEditorWorktreesSync(
  worktreePaths: readonly string[],
): EditorWorktreeTransfer[] {
  return [...new Set(worktreePaths)].map(captureEditorWorktreeSync);
}

/**
 * Stops autosaves and new writes, waits for saves already running, and captures the worktrees.
 * The source keeps its state until the destination confirms; rollback only resumes its timers.
 */
export async function quiesceAndCaptureEditorWorktrees(
  worktreePaths: readonly string[],
): Promise<EditorWorktreeTransfer[]> {
  const paths = [...new Set(worktreePaths)];
  if (paths.length === 0) return [];
  const state = useEditorStore.getState();
  const keys = paths.flatMap((path) =>
    (state.files[path] ?? []).map((file) => documentKey(path, file.path)),
  );
  suspendEditorWrites(paths);
  for (const key of keys) suspendAutosave(key);
  await waitForEditorSaves(paths);
  return captureEditorWorktreesSync(paths).filter(
    (entry) => entry.files.length > 0,
  );
}

export function resumeEditorWorktrees(worktreePaths: readonly string[]): void {
  const paths = [...new Set(worktreePaths)];
  resumeEditorWrites(paths);
  const state = useEditorStore.getState();
  for (const path of paths) {
    for (const file of state.files[path] ?? []) {
      const key = documentKey(path, file.path);
      if (file.dirty && !file.conflict) resumeAutosave(key, AUTOSAVE_DELAY_MS);
      else resumeAutosave(key);
    }
  }
}

export interface ApplyEditorTransferOptions {
  autosave?: boolean;
}

/**
 * Replaces the worktrees with another window's tabs and drafts, and returns what was there
 * before so a failed handoff can put it back.
 */
export function applyEditorWorktrees(
  entries: readonly EditorWorktreeTransfer[],
  options: ApplyEditorTransferOptions = {},
): EditorWorktreeTransfer[] {
  const normalized = normalizeEditorWorktreeTransfers(entries);
  if (!normalized) throw new Error("Invalid editor transfer payload");
  const paths = normalized.map((entry) => entry.worktreePath);
  const previous = captureEditorWorktreesSync(paths);
  for (const entry of normalized) {
    const { worktreePath } = entry;
    const files = entry.files.map((source) => {
      const key = documentKey(worktreePath, source.path);
      resetDocument(key);
      const file = cloneFile(source);
      file.saving = false;
      file.revision = source.revision + 1;
      const document = entry.documents[file.path];
      if (document) {
        file.text = document.text;
        rememberDocumentPosition(key, document.position);
        rememberTransferredText(key, document.text, file.revision);
      }
      if (
        options.autosave !== false &&
        file.dirty &&
        !file.conflict &&
        capturesDocument(file)
      )
        requestDocumentAutosave(key);
      return file;
    });
    const active =
      entry.active !== null && files.some((file) => file.path === entry.active)
        ? entry.active
        : null;
    useEditorStore.setState((state) => ({
      files: { ...state.files, [worktreePath]: files },
      active: { ...state.active, [worktreePath]: active },
    }));
    for (const file of files) {
      if (file.status === "loading" && file.commit === null && !file.reviewPath)
        void useEditorStore.getState().reload(worktreePath, file.path);
    }
  }
  return previous;
}

export function restoreEditorWorktrees(
  previous: readonly EditorWorktreeTransfer[],
): void {
  const withFiles = previous.filter((entry) => entry.files.length > 0);
  const emptied = previous
    .filter((entry) => entry.files.length === 0)
    .map((entry) => entry.worktreePath);
  if (emptied.length > 0) discardEditorWorktrees(emptied);
  if (withFiles.length > 0) applyEditorWorktrees(withFiles);
}

/** Clears worktrees handed off to another window so no timer or save can write them again. */
export function discardEditorWorktrees(worktreePaths: readonly string[]): void {
  const paths = [...new Set(worktreePaths)];
  const state = useEditorStore.getState();
  for (const path of paths) {
    for (const file of state.files[path] ?? []) {
      detachDocument(documentKey(path, file.path));
    }
  }
  useEditorStore.setState((current) => {
    const files = { ...current.files };
    const active = { ...current.active };
    for (const path of paths) {
      delete files[path];
      delete active[path];
    }
    return { files, active };
  });
  resumeEditorWrites(paths);
}
