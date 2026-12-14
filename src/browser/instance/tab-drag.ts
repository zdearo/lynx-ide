import type { BrowserTabDragPayload } from "./browser-instance-actions";
import { hasTabDragPayload, readTabDragPayload } from "./browser-instance-tabs";

export const DEFAULT_SPLIT_DROP_SELECTOR =
  "[data-team-lines], [data-browser-split-drop]";

export interface BrowserTabDragHandlers {
  /** A drop on another browser pane's body moves the tab to that instance. */
  onMove: (targetInstanceId: string) => void;
  /** A drop on the empty canvas space splits the tab into a new instance. */
  onSplit: () => void;
  splitDropSelector?: string;
}

interface DragSession {
  payload: BrowserTabDragPayload;
  handlers: BrowserTabDragHandlers;
  splitDropSelector: string;
  handled: boolean;
  cancelled: boolean;
  cleanup: () => void;
}

let session: DragSession | null = null;
const endListeners = new Set<() => void>();

function targetInTabStrip(target: EventTarget | null): boolean {
  return (
    target instanceof Element &&
    target.closest("[data-browser-tab-strip]") !== null
  );
}

function paneElementOf(target: EventTarget | null): HTMLElement | null {
  if (!(target instanceof Element) || !target.isConnected) return null;
  return target.closest<HTMLElement>("[data-browser-instance-pane]");
}

function canSplitAt(target: EventTarget | null, selector: string): boolean {
  if (!(target instanceof Element) || !target.isConnected) return false;
  if (
    target.closest("[data-browser-instance-pane], [data-browser-tab-strip]") !==
    null
  ) {
    return false;
  }
  try {
    return target.closest(selector) !== null;
  } catch {
    return false;
  }
}

function notifyEnd(): void {
  for (const listener of endListeners) listener();
}

function closeSession(notify: boolean): void {
  if (!session) return;
  session.cleanup();
  session = null;
  if (notify) notifyEnd();
}

function activeSession(dataTransfer: DataTransfer | null): DragSession | null {
  if (session === null || session.cancelled || session.handled) return null;
  if (!hasTabDragPayload(dataTransfer)) return null;
  return session;
}

/** The payload of the active internal drag, for dragover checks (types only). */
export function activeBrowserTabDragSession(
  dataTransfer: DataTransfer | null,
): BrowserTabDragPayload | null {
  return activeSession(dataTransfer)?.payload ?? null;
}

/** The payload of the active internal drag after verifying the drop transfer matches it. */
export function activeBrowserTabDragPayload(
  dataTransfer: DataTransfer | null,
): BrowserTabDragPayload | null {
  const current = activeSession(dataTransfer);
  if (current === null) return null;
  const payload = readTabDragPayload(dataTransfer);
  if (
    payload === null ||
    payload.tabId !== current.payload.tabId ||
    payload.instanceId !== current.payload.instanceId
  ) {
    return null;
  }
  return current.payload;
}

/** Registers a drag session; external or forged drags are ignored without it. */
export function beginBrowserTabDrag(
  payload: BrowserTabDragPayload,
  handlers: BrowserTabDragHandlers,
): void {
  closeSession(false);
  const current: DragSession = {
    payload,
    handlers,
    splitDropSelector:
      handlers.splitDropSelector ?? DEFAULT_SPLIT_DROP_SELECTOR,
    handled: false,
    cancelled: false,
    cleanup: () => {},
  };
  const onDragOver = (event: DragEvent) => {
    if (session !== current) return;
    if (current.cancelled) return;
    if (activeBrowserTabDragSession(event.dataTransfer) === null) return;
    if (targetInTabStrip(event.target)) return;
    const pane = paneElementOf(event.target);
    if (pane !== null) {
      event.stopPropagation();
      const targetInstanceId = pane.dataset.browserInstancePane ?? "";
      if (
        targetInstanceId !== "" &&
        targetInstanceId !== current.payload.instanceId
      ) {
        event.preventDefault();
        if (event.dataTransfer) event.dataTransfer.dropEffect = "move";
      } else if (event.dataTransfer) {
        event.dataTransfer.dropEffect = "none";
      }
      return;
    }
    if (canSplitAt(event.target, current.splitDropSelector)) {
      event.preventDefault();
      event.stopPropagation();
      if (event.dataTransfer) event.dataTransfer.dropEffect = "move";
      return;
    }
    event.stopPropagation();
    if (event.dataTransfer) event.dataTransfer.dropEffect = "none";
  };
  const onDrop = (event: DragEvent) => {
    if (session !== current) return;
    if (targetInTabStrip(event.target)) return;
    if (activeBrowserTabDragPayload(event.dataTransfer) === null) return;
    event.preventDefault();
    event.stopPropagation();
    const cancelled = current.cancelled || current.handled;
    const handlersNow = current.handlers;
    const targetPane = paneElementOf(event.target);
    const targetInstanceId = targetPane?.dataset.browserInstancePane ?? null;
    const split = canSplitAt(event.target, current.splitDropSelector);
    closeSession(true);
    if (cancelled) return;
    if (targetInstanceId !== null) {
      if (targetInstanceId !== current.payload.instanceId) {
        handlersNow.onMove(targetInstanceId);
      }
      return;
    }
    if (split) handlersNow.onSplit();
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (session !== current) return;
    if (event.key !== "Escape") return;
    current.cancelled = true;
    event.preventDefault();
    event.stopPropagation();
    notifyEnd();
  };
  const onDragEnd = () => {
    if (session !== current) return;
    closeSession(true);
  };
  current.cleanup = () => {
    window.removeEventListener("dragover", onDragOver, true);
    window.removeEventListener("drop", onDrop, true);
    window.removeEventListener("keydown", onKeyDown, true);
    window.removeEventListener("dragend", onDragEnd, true);
  };
  window.addEventListener("dragover", onDragOver, true);
  window.addEventListener("drop", onDrop, true);
  window.addEventListener("keydown", onKeyDown, true);
  window.addEventListener("dragend", onDragEnd, true);
  session = current;
}

/** Marks a drop on a tab strip as handled so the outside-drop split does not fire. */
export function completeBrowserTabDrag(): void {
  if (session) session.handled = true;
}

export function endBrowserTabDrag(): void {
  closeSession(true);
}

export function subscribeBrowserTabDragEnd(listener: () => void): () => void {
  endListeners.add(listener);
  return () => {
    endListeners.delete(listener);
  };
}
