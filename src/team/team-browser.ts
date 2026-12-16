import { useMemo } from "react";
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
import {
  clampMediaSize,
  createMediaMapStore,
  mediaLayoutSize,
  mediaNodeSize,
  placeMediaNodes,
  readMediaNodeLayouts,
  resolveMediaCorner,
  saveMediaNodeLayout,
  type MediaNodeLayout,
  type MediaObstacle,
  type MediaPlacement,
  type MediaSizeRule,
} from "@/team/team-media-layout";

const BROWSER_NODE_PREFIX = "browser:";
const BROWSER_LAYOUTS_KEY = "lynx.team.browsers";
const BROWSER_LAYOUT_GAP = 24;

export const BROWSER_MINIMIZED_HEIGHT = 32;
export const BROWSER_DEFAULT_SIZE: CardSize = { width: 560, height: 400 };
const BROWSER_MIN_SIZE: CardSize = { width: 340, height: 240 };
const BROWSER_MAX_SIZE: CardSize = { width: 1920, height: 1080 };

const BROWSER_RULE: MediaSizeRule = {
  defaultSize: BROWSER_DEFAULT_SIZE,
  minSize: BROWSER_MIN_SIZE,
  maxSize: BROWSER_MAX_SIZE,
  minimizedHeight: BROWSER_MINIMIZED_HEIGHT,
  gap: BROWSER_LAYOUT_GAP,
};

export type BrowserNodeLayout = MediaNodeLayout;
export type BrowserObstacle = MediaObstacle;
export type BrowserPlacement = MediaPlacement;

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
  return clampMediaSize(size, BROWSER_RULE);
}

/** The expanded size of a browser node, kept between its limits. */
export function browserLayoutSize(
  layout: BrowserNodeLayout | undefined,
): CardSize {
  return mediaLayoutSize(layout, BROWSER_RULE);
}

/** The size the node is drawn at: a minimized node keeps its width and folds to its header. */
export function browserNodeSize(
  layout: BrowserNodeLayout | undefined,
  resizing?: CardSize | null,
): CardSize {
  return mediaNodeSize(layout, BROWSER_RULE, resizing);
}

export function readBrowserNodeLayouts(
  worktree: string,
): Record<string, BrowserNodeLayout> {
  return readMediaNodeLayouts(BROWSER_LAYOUTS_KEY, BROWSER_RULE, worktree);
}

export const useBrowserMapStore = createMediaMapStore(
  BROWSER_LAYOUTS_KEY,
  BROWSER_RULE,
);

export function saveBrowserNodeLayout(
  worktree: string,
  instanceId: string,
  layout: BrowserNodeLayout,
): void {
  saveMediaNodeLayout(
    useBrowserMapStore,
    BROWSER_LAYOUTS_KEY,
    BROWSER_RULE,
    worktree,
    instanceId,
    layout,
  );
}

/** Nearest corner that does not overlap any obstacle, keeping the requested one when it is free. */
export function resolveBrowserCorner(
  desired: TeamPosition,
  size: CardSize,
  obstacles: readonly BrowserObstacle[],
): TeamPosition {
  return resolveMediaCorner(desired, size, obstacles, BROWSER_LAYOUT_GAP);
}

/** Places each browser node without overlapping another node, keeping saved corners when possible. */
export function placeBrowserNodes(
  nodes: readonly { id: string }[],
  layouts: Readonly<Record<string, BrowserNodeLayout>>,
  obstacles: readonly BrowserObstacle[],
  dragged: { instanceId: string; position: TeamPosition } | null = null,
  resizing: { instanceId: string; size: CardSize } | null = null,
): Map<string, BrowserPlacement> {
  return placeMediaNodes(nodes, layouts, obstacles, {
    rule: BROWSER_RULE,
    dragged,
    resizing,
    nodeIdOf: (node) => browserNodeId(node.id),
  });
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
