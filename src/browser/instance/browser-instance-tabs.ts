import type { BrowserInstanceInfo } from "@/bindings";

import {
  BROWSER_TAB_DRAG_MIME,
  type BrowserInstanceTab,
  type BrowserTabDragPayload,
} from "./browser-instance-actions";

/** Tabs in their persisted order, with a stable fallback for equal positions. */
export function orderedTabs(
  instance: BrowserInstanceInfo,
): BrowserInstanceTab[] {
  return [...instance.tabs].sort(
    (a, b) => a.position - b.position || a.id.localeCompare(b.id),
  );
}

/** True when the requested move would leave the tab list exactly as it is. */
export function isNoOpMove(
  instance: BrowserInstanceInfo,
  tabId: string,
  targetInstanceId: string,
  position: number,
): boolean {
  if (targetInstanceId !== instance.id) return false;
  const ids = orderedTabs(instance).map((tab) => tab.id);
  const current = ids.indexOf(tabId);
  if (current < 0) return false;
  return current === position;
}

/** Reads a tab drag payload from a drop event's transfer. Invalid or foreign data is ignored. */
export function readTabDragPayload(
  dataTransfer: DataTransfer | null,
): BrowserTabDragPayload | null {
  if (dataTransfer === null) return null;
  let raw: string;
  try {
    raw = dataTransfer.getData(BROWSER_TAB_DRAG_MIME);
  } catch {
    return null;
  }
  if (raw === "") return null;
  try {
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null) return null;
    const record = parsed as Record<string, unknown>;
    const tabId = record.tabId;
    const instanceId = record.instanceId;
    if (
      typeof tabId !== "string" ||
      tabId === "" ||
      typeof instanceId !== "string" ||
      instanceId === ""
    ) {
      return null;
    }
    return { tabId, instanceId };
  } catch {
    return null;
  }
}

export function hasTabDragPayload(dataTransfer: DataTransfer | null): boolean {
  if (dataTransfer === null) return false;
  for (let index = 0; index < dataTransfer.types.length; index += 1) {
    if (dataTransfer.types[index] === BROWSER_TAB_DRAG_MIME) return true;
  }
  return false;
}

/** A blank tab (no address yet) shows the new-tab state and can focus its address bar. */
export function isBlankAddress(url: string): boolean {
  const value = url.trim().toLowerCase();
  return value === "" || value === "about:blank";
}
