import type { TeamPosition } from "@/team/team-layout";
import type { CardSize } from "@/team/team-canvas-model";
import { create } from "zustand";

/** A node placed on the Team map, in canvas units. */
export interface MediaNodeLayout {
  x: number;
  y: number;
  width: number;
  height: number;
  minimized: boolean;
}

/** A box already on the map that a media node must not overlap. */
export interface MediaObstacle {
  id: string;
  corner: TeamPosition;
  size: CardSize;
}

/** Where a media node is drawn and its current size. */
export interface MediaPlacement {
  corner: TeamPosition;
  size: CardSize;
  minimized: boolean;
}

/** The limits and spacing shared by the map's media nodes. */
export interface MediaSizeRule {
  defaultSize: CardSize;
  minSize: CardSize;
  maxSize: CardSize;
  minimizedHeight: number;
  gap: number;
}

export function clampMediaSize(size: CardSize, rule: MediaSizeRule): CardSize {
  return {
    width: Math.min(
      rule.maxSize.width,
      Math.max(rule.minSize.width, Math.round(size.width)),
    ),
    height: Math.min(
      rule.maxSize.height,
      Math.max(rule.minSize.height, Math.round(size.height)),
    ),
  };
}

/** The expanded size of a media node, kept between its limits. */
export function mediaLayoutSize(
  layout: MediaNodeLayout | undefined,
  rule: MediaSizeRule,
): CardSize {
  return layout
    ? clampMediaSize({ width: layout.width, height: layout.height }, rule)
    : rule.defaultSize;
}

/** The size the node is drawn at: a minimized node keeps its width and folds to its header. */
export function mediaNodeSize(
  layout: MediaNodeLayout | undefined,
  rule: MediaSizeRule,
  resizing?: CardSize | null,
): CardSize {
  if (resizing) return clampMediaSize(resizing, rule);
  const size = mediaLayoutSize(layout, rule);
  return layout?.minimized
    ? { width: size.width, height: rule.minimizedHeight }
    : size;
}

export function normalizeMediaLayout(
  raw: unknown,
  rule: MediaSizeRule,
): MediaNodeLayout | null {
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
      : rule.defaultSize.width;
  const height =
    typeof record.height === "number" && Number.isFinite(record.height)
      ? record.height
      : rule.defaultSize.height;
  const size = clampMediaSize({ width, height }, rule);
  return {
    x: Math.round(x),
    y: Math.round(y),
    width: size.width,
    height: size.height,
    minimized: record.minimized === true,
  };
}

export function readAllMediaLayouts(
  storageKey: string,
  rule: MediaSizeRule,
): Record<string, Record<string, MediaNodeLayout>> {
  try {
    if (typeof localStorage === "undefined") return {};
    const parsed: unknown = JSON.parse(
      localStorage.getItem(storageKey) ?? "{}",
    );
    if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed))
      return {};
    const result: Record<string, Record<string, MediaNodeLayout>> = {};
    for (const [worktree, value] of Object.entries(
      parsed as Record<string, unknown>,
    )) {
      if (typeof value !== "object" || value === null || Array.isArray(value))
        continue;
      const layouts: Record<string, MediaNodeLayout> = {};
      for (const [nodeId, raw] of Object.entries(
        value as Record<string, unknown>,
      )) {
        const layout = normalizeMediaLayout(raw, rule);
        if (layout) layouts[nodeId] = layout;
      }
      result[worktree] = layouts;
    }
    return result;
  } catch {
    return {};
  }
}

export function readMediaNodeLayouts(
  storageKey: string,
  rule: MediaSizeRule,
  worktree: string,
): Record<string, MediaNodeLayout> {
  return readAllMediaLayouts(storageKey, rule)[worktree] ?? {};
}

function mediaBoxesOverlap(
  corner: TeamPosition,
  size: CardSize,
  otherCorner: TeamPosition,
  otherSize: CardSize,
  gap: number,
): boolean {
  const right = corner.x + size.width;
  const bottom = corner.y + size.height;
  const otherRight = otherCorner.x + otherSize.width;
  const otherBottom = otherCorner.y + otherSize.height;
  return !(
    right + gap <= otherCorner.x ||
    otherRight + gap <= corner.x ||
    bottom + gap <= otherCorner.y ||
    otherBottom + gap <= corner.y
  );
}

/** Nearest corner that does not overlap any obstacle, keeping the requested one when it is free. */
export function resolveMediaCorner(
  desired: TeamPosition,
  size: CardSize,
  obstacles: readonly MediaObstacle[],
  gap: number,
): TeamPosition {
  let corner = desired;
  for (let pass = 0; pass <= obstacles.length; pass += 1) {
    const hits = obstacles.filter((obstacle) =>
      mediaBoxesOverlap(corner, size, obstacle.corner, obstacle.size, gap),
    );
    if (hits.length === 0) return corner;
    const maxRight = Math.max(
      ...hits.map((obstacle) => obstacle.corner.x + obstacle.size.width),
    );
    const maxBottom = Math.max(
      ...hits.map((obstacle) => obstacle.corner.y + obstacle.size.height),
    );
    const right = maxRight + gap;
    const down = maxBottom + gap;
    corner =
      right - corner.x <= down - corner.y
        ? { x: right, y: corner.y }
        : { x: corner.x, y: down };
  }
  return corner;
}

/** Places each media node without overlapping another node, keeping saved corners when possible. */
export function placeMediaNodes<T extends { id: string }>(
  nodes: readonly T[],
  layouts: Readonly<Record<string, MediaNodeLayout>>,
  obstacles: readonly MediaObstacle[],
  options: {
    rule: MediaSizeRule;
    dragged?: { instanceId: string; position: TeamPosition } | null;
    resizing?: { instanceId: string; size: CardSize } | null;
    nodeIdOf?: (node: T) => string;
  },
): Map<string, MediaPlacement> {
  const { rule } = options;
  const dragged = options.dragged ?? null;
  const resizing = options.resizing ?? null;
  const nodeIdOf = options.nodeIdOf ?? ((node: T) => node.id);
  const placed = new Map<string, MediaPlacement>();
  const boxes: MediaObstacle[] = [...obstacles];
  const baseX = boxes.length
    ? Math.min(...boxes.map((obstacle) => obstacle.corner.x))
    : 0;
  const baseY = boxes.length
    ? Math.max(
        ...boxes.map((obstacle) => obstacle.corner.y + obstacle.size.height),
      ) + rule.gap
    : 0;
  let freshIndex = 0;

  for (const node of nodes) {
    const layout = layouts[node.id];
    const size = mediaNodeSize(
      layout,
      rule,
      resizing?.instanceId === node.id ? resizing.size : null,
    );
    let desired: TeamPosition;
    if (dragged?.instanceId === node.id) {
      desired = dragged.position;
    } else if (layout) {
      desired = { x: layout.x, y: layout.y };
    } else {
      desired = {
        x: baseX + freshIndex * (size.width + rule.gap),
        y: baseY,
      };
      freshIndex += 1;
    }
    const corner = resolveMediaCorner(desired, size, boxes, rule.gap);
    placed.set(node.id, {
      corner,
      size,
      minimized: layout?.minimized === true,
    });
    boxes.push({ id: nodeIdOf(node), corner, size });
  }
  return placed;
}

export interface MediaMapState {
  layouts: Record<string, Record<string, MediaNodeLayout>>;
  selected: Record<string, string | null>;
  focused: Record<string, string | null>;
  select: (worktree: string, instanceId: string | null) => void;
  focus: (worktree: string, instanceId: string | null) => void;
}

export function createMediaMapStore(storageKey: string, rule: MediaSizeRule) {
  return create<MediaMapState>((set) => ({
    layouts: readAllMediaLayouts(storageKey, rule),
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
        if (
          previousSelected === instanceId &&
          previousFocused === nextFocused
        ) {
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
}

export type MediaMapStore = ReturnType<typeof createMediaMapStore>;

export function saveMediaNodeLayout(
  store: MediaMapStore,
  storageKey: string,
  rule: MediaSizeRule,
  worktree: string,
  instanceId: string,
  layout: MediaNodeLayout,
): void {
  const normalized = normalizeMediaLayout(layout, rule);
  if (!normalized) return;
  try {
    if (typeof localStorage !== "undefined") {
      const all = readAllMediaLayouts(storageKey, rule);
      all[worktree] = { ...(all[worktree] ?? {}), [instanceId]: normalized };
      localStorage.setItem(storageKey, JSON.stringify(all));
    }
  } catch {
    // Not remembering the map layout is fine.
  }
  store.setState((state) => ({
    layouts: {
      ...state.layouts,
      [worktree]: {
        ...(state.layouts[worktree] ?? {}),
        [instanceId]: normalized,
      },
    },
  }));
}
