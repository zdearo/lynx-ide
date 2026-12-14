import type { EditorState, StateEffect } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";

export const AUTOSAVE_DELAY_MS = 1000;

export interface EditorSelectionPosition {
  anchor: number;
  head: number;
}

export interface EditorScrollPosition {
  top: number;
  left: number;
}

export interface EditorDocumentPosition {
  selection: EditorSelectionPosition | null;
  scroll: EditorScrollPosition | null;
}

export interface EditorDocumentSnapshotData {
  text: string;
  position: EditorDocumentPosition;
}

/** What an open file keeps while another one is on screen: its editor state, undo history included, and its scroll. */
export interface DocumentSnapshot {
  state: EditorState;
  scroll: StateEffect<unknown> | null;
  /** The kept state belongs to one load of the file; a reload makes it stale. */
  revision: number;
  /** Serializable caret and scroll, for moving the document to another window. */
  position?: EditorDocumentPosition;
}

const documents = new Map<string, DocumentSnapshot>();
const detached = new Set<string>();
const pendingPositions = new Map<string, EditorDocumentPosition>();
const pendingAutosaves = new Set<string>();
const transferredTexts = new Map<string, { text: string; revision: number }>();

export function documentKey(worktreePath: string, path: string): string {
  return `${worktreePath}\u0000${path}`;
}

export function getDocument(key: string): DocumentSnapshot | undefined {
  return documents.get(key);
}

export function setDocument(key: string, snapshot: DocumentSnapshot): void {
  if (detached.has(key)) return;
  documents.set(key, snapshot);
}

function clearAutosaveTimer(key: string): void {
  const slot = autosaves.get(key);
  if (!slot) return;
  clearTimeout(slot.timer);
  slot.timer = undefined;
}

export function forgetDocument(key: string): void {
  clearAutosaveTimer(key);
  documents.delete(key);
  autosaves.delete(key);
  pendingPositions.delete(key);
  pendingAutosaves.delete(key);
  transferredTexts.delete(key);
  detached.delete(key);
}

/** Clears every bit of state for a document before importing another window's copy. */
export function resetDocument(key: string): void {
  clearAutosaveTimer(key);
  documents.delete(key);
  autosaves.delete(key);
  liveViews.delete(key);
  pendingPositions.delete(key);
  pendingAutosaves.delete(key);
  transferredTexts.delete(key);
  detached.delete(key);
}

/** Forgets a document that left this window, and ignores the unmounting editor's cleanup write. */
export function detachDocument(key: string): void {
  resetDocument(key);
  detached.add(key);
}

export function clearDetachedDocument(key: string): void {
  detached.delete(key);
}

export function rememberDocumentPosition(
  key: string,
  position: EditorDocumentPosition,
): void {
  pendingPositions.set(key, clonePosition(position));
}

export function takeDocumentPosition(
  key: string,
): EditorDocumentPosition | undefined {
  const position = pendingPositions.get(key);
  pendingPositions.delete(key);
  return position ? clonePosition(position) : undefined;
}

export function requestDocumentAutosave(key: string): void {
  pendingAutosaves.add(key);
}

export function takeAutosaveRequest(key: string): boolean {
  const requested = pendingAutosaves.has(key);
  pendingAutosaves.delete(key);
  return requested;
}

export function rememberTransferredText(
  key: string,
  text: string,
  revision: number,
): void {
  transferredTexts.set(key, { text, revision });
}

/** The draft text of a file, from the live view, the kept state or an imported transfer. */
export function documentText(
  key: string,
  revision: number,
): string | undefined {
  const live = liveViews.get(key);
  if (live) return live().text;
  const kept = documents.get(key);
  if (kept?.revision === revision) return kept.state.doc.toString();
  const transferred = transferredTexts.get(key);
  if (transferred?.revision === revision) return transferred.text;
  return undefined;
}

function clonePosition(
  position: EditorDocumentPosition,
): EditorDocumentPosition {
  return {
    selection: position.selection ? { ...position.selection } : null,
    scroll: position.scroll ? { ...position.scroll } : null,
  };
}

/**
 * The autosave of one file. It lives here, not in the editor component, because the kept editor
 * state keeps its extensions: a view built from it later still calls into the first one's closures.
 */
export interface AutosaveSlot {
  timer: ReturnType<typeof setTimeout> | undefined;
  /** The view on screen for the file, if one is. */
  view: EditorView | undefined;
  save: (text: string) => void;
  /** A window transfer owns the file: no timer may write it until the move resolves. */
  suspended: boolean;
}

const autosaves = new Map<string, AutosaveSlot>();

export function autosaveSlot(key: string): AutosaveSlot {
  let slot = autosaves.get(key);
  if (!slot) {
    slot = {
      timer: undefined,
      view: undefined,
      save: () => {},
      suspended: false,
    };
    autosaves.set(key, slot);
  }
  return slot;
}

/** Stops a pending autosave without writing it; the draft travels with the transfer. */
export function suspendAutosave(key: string): void {
  pendingAutosaves.delete(key);
  const slot = autosaves.get(key);
  if (!slot) return;
  clearTimeout(slot.timer);
  slot.timer = undefined;
  slot.suspended = true;
}

/** Lets the file's own window write again after a failed move. */
export function resumeAutosave(key: string, delayMs?: number): void {
  const slot = autosaves.get(key);
  if (!slot) return;
  slot.suspended = false;
  if (delayMs === undefined || !slot.view || slot.timer !== undefined) return;
  slot.timer = setTimeout(() => {
    slot.timer = undefined;
    if (slot.suspended || !slot.view) return;
    slot.save(slot.view.state.doc.toString());
  }, delayMs);
}

const liveViews = new Map<string, () => EditorDocumentSnapshotData>();

/** The state on screen for a file, for actions that start outside the editor. */
export function liveDocumentState(
  key: string,
): EditorDocumentSnapshotData | undefined {
  return liveViews.get(key)?.();
}

/** The text on screen for a file, for actions that start outside the editor. */
export function liveText(key: string): string | undefined {
  return liveViews.get(key)?.().text;
}

export function setLiveDocument(
  key: string,
  read: (() => EditorDocumentSnapshotData) | null,
): void {
  if (read) liveViews.set(key, read);
  else liveViews.delete(key);
}

export function setLiveText(key: string, read: (() => string) | null): void {
  if (read)
    setLiveDocument(key, () => ({
      text: read(),
      position: { selection: null, scroll: null },
    }));
  else setLiveDocument(key, null);
}
