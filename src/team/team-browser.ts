import { useMemo } from "react";
import { create } from "zustand";
import { useShallow } from "zustand/react/shallow";

import {
  commands,
  type BrowserInstanceInfo,
  type BrowserTabInfo,
  type BrowserTabState,
} from "@/bindings";
import { useBrowserReveal } from "@/browser/hub/browser-reveal";
import { useBrowserRegistry } from "@/browser/registry/browser-registry-store";
import { unwrap } from "@/lib/ipc-result";
import type { CardSize } from "@/team/team-canvas-model";
import type { TeamMember } from "@/team/team-fixtures";
import type { TeamPosition } from "@/team/team-layout";

const BROWSER_NODE_PREFIX = "browser:";
const BROWSER_LAYOUTS_KEY = "lynx.team.browsers";
const BROWSER_LAYOUT_GAP = 24;

export const BROWSER_MINIMIZED_HEIGHT = 32;
export const BROWSER_DEFAULT_SIZE: CardSize = { width: 560, height: 400 };
const BROWSER_MIN_SIZE: CardSize = { width: 340, height: 240 };
const BROWSER_MAX_SIZE: CardSize = { width: 1920, height: 1080 };

export interface BrowserNodeLayout {
  x: number;
  y: number;
  width: number;
  height: number;
  minimized: boolean;
}

export interface BrowserObstacle {
  id: string;
  corner: TeamPosition;
  size: CardSize;
}

export interface BrowserPlacement {
  corner: TeamPosition;
  size: CardSize;
  minimized: boolean;
}

export function browserNodeId(tabId: string): string {
  return `${BROWSER_NODE_PREFIX}${tabId}`;
}

export function browserTabIdOf(nodeId: string): string | null {
  return nodeId.startsWith(BROWSER_NODE_PREFIX)
    ? nodeId.slice(BROWSER_NODE_PREFIX.length)
    : null;
}

/** @deprecated Browser nodes are keyed by tab id now. */
export function browserInstanceIdOf(nodeId: string): string | null {
  return browserTabIdOf(nodeId);
}

function isWorkspaceBrowserInstance(
  instance: BrowserInstanceInfo,
  worktree: string,
): boolean {
  return (
    instance.owner.kind === "workspace" &&
    instance.owner.worktreePath === worktree
  );
}

/** Workspace-owned browser instances of one worktree, deduplicated by id, in registry order. */
export function workspaceBrowserInstances(
  instances: readonly BrowserInstanceInfo[],
  worktree: string,
): BrowserInstanceInfo[] {
  const seen = new Set<string>();
  const result: BrowserInstanceInfo[] = [];
  for (const instance of instances) {
    if (
      !isWorkspaceBrowserInstance(instance, worktree) ||
      seen.has(instance.id)
    )
      continue;
    seen.add(instance.id);
    result.push(instance);
  }
  return result;
}

export function useWorkspaceBrowserInstances(
  worktree: string,
): BrowserInstanceInfo[] {
  const instances = useBrowserRegistry((state) => state.instances);
  return useMemo(
    () => workspaceBrowserInstances(instances, worktree),
    [instances, worktree],
  );
}

/** One workspace browser tab, the independent node the canvas draws. */
export interface WorkspaceBrowserTab {
  /** The stable tab id, which is also the browser node's identity. */
  id: string;
  tabId: string;
  instanceId: string;
  instance: BrowserInstanceInfo;
  tab: BrowserTabInfo;
}

export function orderedBrowserTabs(
  instance: BrowserInstanceInfo,
): BrowserTabInfo[] {
  return [...instance.tabs].sort(
    (a, b) => a.position - b.position || a.id.localeCompare(b.id),
  );
}

/** Every workspace tab of one worktree, deduplicated by tab id, in registry order. */
export function workspaceBrowserTabs(
  instances: readonly BrowserInstanceInfo[],
  worktree: string,
): WorkspaceBrowserTab[] {
  const seen = new Set<string>();
  const result: WorkspaceBrowserTab[] = [];
  for (const instance of workspaceBrowserInstances(instances, worktree)) {
    for (const tab of orderedBrowserTabs(instance)) {
      if (seen.has(tab.id)) continue;
      seen.add(tab.id);
      result.push({
        id: tab.id,
        tabId: tab.id,
        instanceId: instance.id,
        instance,
        tab,
      });
    }
  }
  return result;
}

export function useWorkspaceBrowserTabs(
  worktree: string,
): WorkspaceBrowserTab[] {
  const instances = useBrowserRegistry((state) => state.instances);
  return useMemo(
    () => workspaceBrowserTabs(instances, worktree),
    [instances, worktree],
  );
}

/** A browser tab's link to one team member: the worker whose session owns it, or a member it is shared with. */
export interface BrowserMemberLink {
  browserId: string;
  member: TeamMember;
  kind: "owner" | "shared";
}

export type BrowserLinkState = Pick<
  BrowserTabState,
  "ownerSessionId" | "sharedMemberIds"
>;

function browserLinkKeys(
  tabs: readonly WorkspaceBrowserTab[],
  states: Readonly<Record<string, BrowserLinkState | undefined>>,
): string[] {
  return tabs.map((browser) => {
    const state = states[browser.tabId];
    return JSON.stringify([
      browser.tabId,
      state?.ownerSessionId ?? null,
      state?.sharedMemberIds ?? [],
    ]);
  });
}

function browserLinkStatesFromKeys(
  keys: readonly string[],
): Record<string, BrowserLinkState> {
  const states: Record<string, BrowserLinkState> = {};
  for (const key of keys) {
    const [tabId, ownerSessionId, sharedMemberIds] = JSON.parse(key) as [
      string,
      string | null,
      string[],
    ];
    states[tabId] = { ownerSessionId, sharedMemberIds };
  }
  return states;
}

/**
 * The visual links between browser nodes and team members: a tab's owning worker first, then the members
 * it is shared with. A session or member that is no longer on the team draws no link.
 */
export function browserMemberLinks(
  tabs: readonly WorkspaceBrowserTab[],
  states: Readonly<Record<string, BrowserLinkState | undefined>>,
  members: readonly TeamMember[],
): BrowserMemberLink[] {
  const byId = new Map(members.map((member) => [member.id, member]));
  const bySession = new Map(
    members.flatMap((member) =>
      member.kind === "agent" && member.sessionId !== null
        ? [[member.sessionId, member] as const]
        : [],
    ),
  );
  const links: BrowserMemberLink[] = [];
  const seen = new Set<string>();
  const add = (
    browserId: string,
    member: TeamMember | undefined,
    kind: BrowserMemberLink["kind"],
  ) => {
    if (member === undefined) return;
    const key = `${browserId}\u0000${member.id}`;
    if (seen.has(key)) return;
    seen.add(key);
    links.push({ browserId, member, kind });
  };
  for (const browser of tabs) {
    const state = states[browser.tabId];
    if (state === undefined) continue;
    if (state.ownerSessionId !== null) {
      add(browser.tabId, bySession.get(state.ownerSessionId), "owner");
    }
    for (const memberId of state.sharedMemberIds) {
      add(browser.tabId, byId.get(memberId), "shared");
    }
  }
  return links;
}

/**
 * The links of the browser nodes on the signed registry state. Only ownership or shares change the
 * selection, so tab repaints do not rerender the canvas.
 */
export function useBrowserMemberLinks(
  tabs: readonly WorkspaceBrowserTab[],
  members: readonly TeamMember[],
): BrowserMemberLink[] {
  const keys = useBrowserRegistry(
    useShallow((state) => browserLinkKeys(tabs, state.states)),
  );
  return useMemo(
    () => browserMemberLinks(tabs, browserLinkStatesFromKeys(keys), members),
    [tabs, members, keys],
  );
}

/** The tab a reveal asks for, or the instance's selected tab when the reveal names none. */
export function resolveBrowserTabId(
  instance: BrowserInstanceInfo,
  requested?: string | null,
): string | null {
  const tabs = orderedBrowserTabs(instance);
  if (requested !== undefined && requested !== null) {
    return tabs.find((tab) => tab.id === requested)?.id ?? null;
  }
  if (instance.selectedTabId !== null) {
    const selected = tabs.find((tab) => tab.id === instance.selectedTabId);
    if (selected) return selected.id;
  }
  return tabs.find((tab) => tab.selected)?.id ?? tabs[0]?.id ?? null;
}

export function clampBrowserSize(size: CardSize): CardSize {
  return {
    width: Math.min(
      BROWSER_MAX_SIZE.width,
      Math.max(BROWSER_MIN_SIZE.width, Math.round(size.width)),
    ),
    height: Math.min(
      BROWSER_MAX_SIZE.height,
      Math.max(BROWSER_MIN_SIZE.height, Math.round(size.height)),
    ),
  };
}

/** The expanded size of a browser node, kept between its limits. */
export function browserLayoutSize(
  layout: BrowserNodeLayout | undefined,
): CardSize {
  return layout
    ? clampBrowserSize({ width: layout.width, height: layout.height })
    : BROWSER_DEFAULT_SIZE;
}

/** The size the node is drawn at: a minimized node keeps its width and folds to its header. */
export function browserNodeSize(
  layout: BrowserNodeLayout | undefined,
  resizing?: CardSize | null,
): CardSize {
  if (resizing) return clampBrowserSize(resizing);
  const size = browserLayoutSize(layout);
  return layout?.minimized
    ? { width: size.width, height: BROWSER_MINIMIZED_HEIGHT }
    : size;
}

function normalizeLayout(raw: unknown): BrowserNodeLayout | null {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw))
    return null;
  const record = raw as Record<string, unknown>;
  const x = record.x;
  const y = record.y;
  if (
    typeof x !== "number" ||
    !Number.isFinite(x) ||
    typeof y !== "number" ||
    !Number.isFinite(y)
  ) {
    return null;
  }
  const width =
    typeof record.width === "number" && Number.isFinite(record.width)
      ? record.width
      : BROWSER_DEFAULT_SIZE.width;
  const height =
    typeof record.height === "number" && Number.isFinite(record.height)
      ? record.height
      : BROWSER_DEFAULT_SIZE.height;
  const size = clampBrowserSize({ width, height });
  return {
    x: Math.round(x),
    y: Math.round(y),
    width: size.width,
    height: size.height,
    minimized: record.minimized === true,
  };
}

function readAllLayouts(): Record<string, Record<string, BrowserNodeLayout>> {
  try {
    if (typeof localStorage === "undefined") return {};
    const parsed: unknown = JSON.parse(
      localStorage.getItem(BROWSER_LAYOUTS_KEY) ?? "{}",
    );
    if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed))
      return {};
    const result: Record<string, Record<string, BrowserNodeLayout>> = {};
    for (const [worktree, value] of Object.entries(
      parsed as Record<string, unknown>,
    )) {
      if (typeof value !== "object" || value === null || Array.isArray(value))
        continue;
      const layouts: Record<string, BrowserNodeLayout> = {};
      for (const [instanceId, raw] of Object.entries(
        value as Record<string, unknown>,
      )) {
        const layout = normalizeLayout(raw);
        if (layout) layouts[instanceId] = layout;
      }
      result[worktree] = layouts;
    }
    return result;
  } catch {
    return {};
  }
}

export function readBrowserNodeLayouts(
  worktree: string,
): Record<string, BrowserNodeLayout> {
  return readAllLayouts()[worktree] ?? {};
}

export interface BrowserMapState {
  layouts: Record<string, Record<string, BrowserNodeLayout>>;
  selected: Record<string, string | null>;
  focused: Record<string, string | null>;
  select: (worktree: string, instanceId: string | null) => void;
  focus: (worktree: string, instanceId: string | null) => void;
}

export const useBrowserMapStore = create<BrowserMapState>((set) => ({
  layouts: readAllLayouts(),
  selected: {},
  focused: {},

  select(worktree, instanceId) {
    set((state) => {
      const previousSelected = state.selected[worktree] ?? null;
      const previousFocused = state.focused[worktree] ?? null;
      const nextFocused =
        instanceId !== null && previousFocused === instanceId
          ? previousFocused
          : null;
      if (previousSelected === instanceId && previousFocused === nextFocused) {
        return state;
      }
      return {
        selected: { ...state.selected, [worktree]: instanceId },
        focused: { ...state.focused, [worktree]: nextFocused },
      };
    });
  },

  focus(worktree, instanceId) {
    set((state) => {
      if ((state.focused[worktree] ?? null) === instanceId) return state;
      return { focused: { ...state.focused, [worktree]: instanceId } };
    });
  },
}));

export function saveBrowserNodeLayout(
  worktree: string,
  instanceId: string,
  layout: BrowserNodeLayout,
): void {
  const normalized = normalizeLayout(layout);
  if (!normalized) return;
  try {
    if (typeof localStorage !== "undefined") {
      const all = readAllLayouts();
      all[worktree] = { ...(all[worktree] ?? {}), [instanceId]: normalized };
      localStorage.setItem(BROWSER_LAYOUTS_KEY, JSON.stringify(all));
    }
  } catch {
    // Not remembering the browser map layout is fine.
  }
  useBrowserMapStore.setState((state) => ({
    layouts: {
      ...state.layouts,
      [worktree]: {
        ...(state.layouts[worktree] ?? {}),
        [instanceId]: normalized,
      },
    },
  }));
}

function boxesOverlap(
  corner: TeamPosition,
  size: CardSize,
  otherCorner: TeamPosition,
  otherSize: CardSize,
): boolean {
  const right = corner.x + size.width;
  const bottom = corner.y + size.height;
  const otherRight = otherCorner.x + otherSize.width;
  const otherBottom = otherCorner.y + otherSize.height;
  return !(
    right + BROWSER_LAYOUT_GAP <= otherCorner.x ||
    otherRight + BROWSER_LAYOUT_GAP <= corner.x ||
    bottom + BROWSER_LAYOUT_GAP <= otherCorner.y ||
    otherBottom + BROWSER_LAYOUT_GAP <= corner.y
  );
}

/** Nearest corner that does not overlap any obstacle, keeping the requested one when it is free. */
export function resolveBrowserCorner(
  desired: TeamPosition,
  size: CardSize,
  obstacles: readonly BrowserObstacle[],
): TeamPosition {
  let corner = desired;
  for (let pass = 0; pass <= obstacles.length; pass += 1) {
    const hits = obstacles.filter((obstacle) =>
      boxesOverlap(corner, size, obstacle.corner, obstacle.size),
    );
    if (hits.length === 0) return corner;
    const maxRight = Math.max(
      ...hits.map((obstacle) => obstacle.corner.x + obstacle.size.width),
    );
    const maxBottom = Math.max(
      ...hits.map((obstacle) => obstacle.corner.y + obstacle.size.height),
    );
    const right = maxRight + BROWSER_LAYOUT_GAP;
    const down = maxBottom + BROWSER_LAYOUT_GAP;
    corner =
      right - corner.x <= down - corner.y
        ? { x: right, y: corner.y }
        : { x: corner.x, y: down };
  }
  return corner;
}

/** Places each browser node without overlapping another node, keeping saved corners when possible. */
export function placeBrowserNodes(
  nodes: readonly { id: string }[],
  layouts: Readonly<Record<string, BrowserNodeLayout>>,
  obstacles: readonly BrowserObstacle[],
  dragged: { instanceId: string; position: TeamPosition } | null = null,
  resizing: { instanceId: string; size: CardSize } | null = null,
): Map<string, BrowserPlacement> {
  const placed = new Map<string, BrowserPlacement>();
  const boxes: BrowserObstacle[] = [...obstacles];
  const baseX = boxes.length
    ? Math.min(...boxes.map((obstacle) => obstacle.corner.x))
    : 0;
  const baseY = boxes.length
    ? Math.max(
        ...boxes.map((obstacle) => obstacle.corner.y + obstacle.size.height),
      ) + BROWSER_LAYOUT_GAP
    : 0;
  let freshIndex = 0;

  for (const node of nodes) {
    const layout = layouts[node.id];
    const size = browserNodeSize(
      layout,
      resizing?.instanceId === node.id ? resizing.size : null,
    );
    let desired: TeamPosition;
    if (dragged?.instanceId === node.id) {
      desired = dragged.position;
    } else if (layout) {
      desired = { x: layout.x, y: layout.y };
    } else {
      desired = {
        x: baseX + freshIndex * (size.width + BROWSER_LAYOUT_GAP),
        y: baseY,
      };
      freshIndex += 1;
    }
    const corner = resolveBrowserCorner(desired, size, boxes);
    placed.set(node.id, {
      corner,
      size,
      minimized: layout?.minimized === true,
    });
    boxes.push({ id: browserNodeId(node.id), corner, size });
  }
  return placed;
}

export function openBrowserInstance(instanceId: string): void {
  void useBrowserRegistry
    .getState()
    .openInstance(instanceId)
    .catch(() => {});
}

const tabOpenInFlight = new Map<string, Promise<void>>();

async function openBrowserTabNow(
  instanceId: string,
  tabId: string,
): Promise<void> {
  const initial = useBrowserRegistry.getState();
  const instance = initial.instances.find((entry) => entry.id === instanceId);
  const tab = instance?.tabs.find((entry) => entry.id === tabId);
  if (!instance || !tab) return;
  const existing = initial.states[tabId];
  if (existing?.open === true && existing.page !== null) return;
  initial.clearError();
  try {
    const state = await unwrap(commands.browserTabOpen(tabId, false));
    if (state.tabId !== tabId || state.instanceId !== instanceId) return;
    const store = useBrowserRegistry.getState();
    if (store.states[tabId] !== existing) return;
    const owner = store.instances.find((entry) => entry.id === instanceId);
    if (!owner?.tabs.some((entry) => entry.id === tabId)) return;
    store.applyTabState(state);
  } catch (error) {
    const store = useBrowserRegistry.getState();
    if (store.states[tabId] !== existing) return;
    store.setFailure(error);
  }
}

/** Opens only one logical tab, lazily restoring it without opening its siblings. */
export function openBrowserTab(
  instanceId: string,
  tabId: string,
): Promise<void> {
  const pending = tabOpenInFlight.get(tabId);
  if (pending !== undefined) return pending;
  const task = openBrowserTabNow(instanceId, tabId).finally(() => {
    tabOpenInFlight.delete(tabId);
  });
  tabOpenInFlight.set(tabId, task);
  return task;
}

export async function createWorkspaceBrowser(
  worktree: string,
): Promise<BrowserInstanceInfo | null> {
  if (!worktree) return null;
  const store = useBrowserRegistry.getState();
  const instance = await store.createInstance({
    kind: "workspace",
    worktreePath: worktree,
  });
  if (!instance) return null;
  const tabId = resolveBrowserTabId(instance);
  const reveal = useBrowserReveal.getState();
  if (tabId === null) reveal.reveal(worktree, instance.id);
  else reveal.reveal(worktree, instance.id, tabId);
  return instance;
}
