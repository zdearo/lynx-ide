import type { BrowserInstanceInfo } from "@/bindings";

/** Actions may return a promise; the pane never blocks its own controls on one. */
export type BrowserInstanceActionResult = void | Promise<void>;

/**
 * Everything the pane asks the parent (store, gallery or canvas) to do. The pane owns no
 * global state, opens no IPC and never mutates a live page itself: each callback receives stable
 * logical ids (tab/instance) or the live numeric page id of the selected tab.
 */
export interface BrowserInstanceActions {
  /** Creates a tab in an instance and selects it. `activate` asks to restore/open its page now. */
  createTab(
    instanceId: string,
    url?: string | null,
    activate?: boolean,
  ): BrowserInstanceActionResult;
  /** Selects a tab; the parent lazily restores or opens its page when it has none yet. */
  selectTab(tabId: string): BrowserInstanceActionResult;
  /** Closes a tab and its live page, if any. */
  closeTab(tabId: string): BrowserInstanceActionResult;
  /**
   * Moves a tab to an instance at a 0-based position. Moving inside the same instance reorders it;
   * omitting the position appends it.
   */
  moveTab(
    tabId: string,
    targetInstanceId: string,
    position?: number,
  ): BrowserInstanceActionResult;
  /** Splits a tab into a new instance (its own window), keeping the logical tab. */
  splitTab(tabId: string): BrowserInstanceActionResult;
  /** Duplicates a tab in the same instance. */
  duplicateTab(tabId: string): BrowserInstanceActionResult;
  /** Opens a persisted/restored tab that has no live page yet. */
  openRestoredTab(tabId: string): BrowserInstanceActionResult;
  /** Navigates a live page to a URL or raw search text; the parent resolves searches. */
  navigate(page: number, input: string): BrowserInstanceActionResult;
  goBack(page: number): BrowserInstanceActionResult;
  goForward(page: number): BrowserInstanceActionResult;
  /** Reloads a page; `ignoreCache` true means a hard reload from the server. */
  reload(page: number, ignoreCache?: boolean): BrowserInstanceActionResult;
  stop(page: number): BrowserInstanceActionResult;
  /** Finds `text` in a live page. `findNext` advances the current search in `forward` direction. */
  findInPage(
    page: number,
    text: string,
    forward: boolean,
    matchCase: boolean,
    findNext: boolean,
  ): BrowserInstanceActionResult;
  stopFind(page: number): BrowserInstanceActionResult;
  /** Sets the web content zoom percentage (not the canvas camera or viewport preset). */
  setZoom(page: number, percent: number): BrowserInstanceActionResult;
  /** Mutes or unmutes the live page's audio. */
  setMuted(page: number, muted: boolean): BrowserInstanceActionResult;
  detach(page: number): BrowserInstanceActionResult;
  attach(page: number): BrowserInstanceActionResult;
  takeControl(page: number): BrowserInstanceActionResult;
  giveBack(page: number): BrowserInstanceActionResult;
  /** Makes the tab the owner's agent tab. Optional: omitted hides the agent assignment button. */
  assignAgent?(page: number): BrowserInstanceActionResult;
  /** Shares a tab with one worker of its worktree. Optional: omitted hides the per-tab sharing menu. */
  shareTab?(tabId: string, memberId: string): BrowserInstanceActionResult;
  /** Revokes one worker's share of a tab. */
  revokeTab?(tabId: string, memberId: string): BrowserInstanceActionResult;
  /** Drops an agent's explicit viewport, so the page follows the surface canvas again. */
  clearViewport?(page: number): BrowserInstanceActionResult;
}

/** A lightweight target for the tab menu's "Move to …" list. */
export interface BrowserInstanceTarget {
  id: string;
  title: string;
}

export type BrowserViewportPreset =
  "responsive" | "desktop" | "tablet" | "mobile";

export interface BrowserViewportSize {
  width: number;
  height: number;
}

export const BROWSER_VIEWPORT_PRESETS: Readonly<
  Record<Exclude<BrowserViewportPreset, "responsive">, BrowserViewportSize>
> = {
  desktop: { width: 1280, height: 800 },
  tablet: { width: 768, height: 1024 },
  mobile: { width: 390, height: 844 },
};

export const BROWSER_TAB_DRAG_MIME = "application/x-lynx-browser-tab";

export interface BrowserTabDragPayload {
  tabId: string;
  instanceId: string;
}

export type BrowserInstanceTab = BrowserInstanceInfo["tabs"][number];

export const BROWSER_VIEWPORT_LIST: readonly BrowserViewportPreset[] = [
  "responsive",
  "desktop",
  "tablet",
  "mobile",
];

export const BROWSER_ZOOM_MIN = 25;
export const BROWSER_ZOOM_MAX = 500;
export const BROWSER_ZOOM_STEP = 10;

export function clampBrowserZoom(percent: number): number {
  if (!Number.isFinite(percent)) return 100;
  return Math.min(
    BROWSER_ZOOM_MAX,
    Math.max(BROWSER_ZOOM_MIN, Math.round(percent)),
  );
}

export function nextBrowserZoom(current: number, direction: 1 | -1): number {
  const base = Number.isFinite(current) ? current : 100;
  return clampBrowserZoom(base + direction * BROWSER_ZOOM_STEP);
}
