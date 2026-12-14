import { useMemo } from "react";
import { create } from "zustand";

import type { BrowserInstanceInfo } from "@/bindings";
import { useBrowserReveal } from "@/browser/hub/browser-reveal";
import { useBrowserRegistry } from "@/browser/registry/browser-registry-store";
import type { CardSize } from "@/team/team-canvas-model";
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

export function browserNodeId(instanceId: string): string {
  return `${BROWSER_NODE_PREFIX}${instanceId}`;
}

export function browserInstanceIdOf(nodeId: string): string | null {
  return nodeId.startsWith(BROWSER_NODE_PREFIX)
    ? nodeId.slice(BROWSER_NODE_PREFIX.length)
    : null;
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
  instances: readonly BrowserInstanceInfo[],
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

  for (const instance of instances) {
    const layout = layouts[instance.id];
    const size = browserNodeSize(
      layout,
      resizing?.instanceId === instance.id ? resizing.size : null,
    );
    let desired: TeamPosition;
    if (dragged?.instanceId === instance.id) {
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
    placed.set(instance.id, {
      corner,
      size,
      minimized: layout?.minimized === true,
    });
    boxes.push({ id: browserNodeId(instance.id), corner, size });
  }
  return placed;
}

export function openBrowserInstance(instanceId: string): void {
  void useBrowserRegistry
    .getState()
    .openInstance(instanceId)
    .catch(() => {});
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
  useBrowserReveal.getState().reveal(worktree, instance.id);
  return instance;
}
