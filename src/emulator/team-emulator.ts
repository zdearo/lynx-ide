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
import type { CardSize } from "@/team/team-canvas-model";
import type { TeamPosition } from "@/team/team-layout";
import type { EmulatorSession } from "@/emulator/emulator-api";
import { useEmulatorStore } from "@/emulator/emulator-store";

const EMULATOR_NODE_PREFIX = "emulator:";
const EMULATOR_LAYOUTS_KEY = "lynx.team.emulators";
export const EMULATOR_LAYOUT_GAP = 24;
export const EMULATOR_MINIMIZED_HEIGHT = 32;
export const EMULATOR_DEFAULT_SIZE: CardSize = { width: 360, height: 640 };
const EMULATOR_MIN_SIZE: CardSize = { width: 240, height: 320 };
const EMULATOR_MAX_SIZE: CardSize = { width: 1920, height: 1600 };

const EMULATOR_RULE: MediaSizeRule = {
  defaultSize: EMULATOR_DEFAULT_SIZE,
  minSize: EMULATOR_MIN_SIZE,
  maxSize: EMULATOR_MAX_SIZE,
  minimizedHeight: EMULATOR_MINIMIZED_HEIGHT,
  gap: EMULATOR_LAYOUT_GAP,
};

export type EmulatorNodeLayout = MediaNodeLayout;
export type EmulatorObstacle = MediaObstacle;
export type EmulatorPlacement = MediaPlacement;

export function emulatorNodeId(sessionId: string): string {
  return `${EMULATOR_NODE_PREFIX}${sessionId}`;
}

export function emulatorSessionIdOf(nodeId: string): string | null {
  return nodeId.startsWith(EMULATOR_NODE_PREFIX)
    ? nodeId.slice(EMULATOR_NODE_PREFIX.length)
    : null;
}

export function clampEmulatorSize(size: CardSize): CardSize {
  return clampMediaSize(size, EMULATOR_RULE);
}

/** The expanded size of an emulator node, kept between its limits. */
export function emulatorLayoutSize(
  layout: EmulatorNodeLayout | undefined,
): CardSize {
  return mediaLayoutSize(layout, EMULATOR_RULE);
}

/** The size the node is drawn at: a minimized node keeps its width and folds to its header. */
export function emulatorNodeSize(
  layout: EmulatorNodeLayout | undefined,
  resizing?: CardSize | null,
): CardSize {
  return mediaNodeSize(layout, EMULATOR_RULE, resizing);
}

export function readEmulatorNodeLayouts(
  worktree: string,
): Record<string, EmulatorNodeLayout> {
  return readMediaNodeLayouts(EMULATOR_LAYOUTS_KEY, EMULATOR_RULE, worktree);
}

export const useEmulatorMapStore = createMediaMapStore(
  EMULATOR_LAYOUTS_KEY,
  EMULATOR_RULE,
);

/** Nearest corner that does not overlap any obstacle, keeping the requested one when it is free. */
export function resolveEmulatorCorner(
  desired: TeamPosition,
  size: CardSize,
  obstacles: readonly EmulatorObstacle[],
): TeamPosition {
  return resolveMediaCorner(desired, size, obstacles, EMULATOR_LAYOUT_GAP);
}

export function saveEmulatorNodeLayout(
  worktree: string,
  sessionId: string,
  layout: EmulatorNodeLayout,
): void {
  saveMediaNodeLayout(
    useEmulatorMapStore,
    EMULATOR_LAYOUTS_KEY,
    EMULATOR_RULE,
    worktree,
    sessionId,
    layout,
  );
}

/** Places each emulator node without overlapping others, keeping saved corners when possible. */
export function placeEmulatorNodes(
  sessions: readonly { id: string }[],
  layouts: Readonly<Record<string, EmulatorNodeLayout>>,
  obstacles: readonly EmulatorObstacle[],
  dragged: { instanceId: string; position: TeamPosition } | null = null,
  resizing: { instanceId: string; size: CardSize } | null = null,
): Map<string, EmulatorPlacement> {
  return placeMediaNodes(sessions, layouts, obstacles, {
    rule: EMULATOR_RULE,
    dragged,
    resizing,
    nodeIdOf: (session) => emulatorNodeId(session.id),
  });
}

/** The portrait/landscape display size of a session at its current rotation. */
export function emulatorVisualSize(
  session: Pick<EmulatorSession, "width" | "height" | "rotation">,
  fallback: CardSize = { width: 1080, height: 2400 },
): CardSize {
  const baseWidth =
    session.width !== null && session.width > 0
      ? session.width
      : fallback.width;
  const baseHeight =
    session.height !== null && session.height > 0
      ? session.height
      : fallback.height;
  const quarterTurn = session.rotation === 90 || session.rotation === 270;
  // Device width/height may already be in the rotated orientation; only swap a portrait pair once.
  if (quarterTurn && baseWidth < baseHeight) {
    return { width: baseHeight, height: baseWidth };
  }
  return { width: baseWidth, height: baseHeight };
}

/** Starts or attaches an Android emulator for a worktree and asks the map to reveal it. */
export async function addEmulatorForWorktree(
  worktree: string,
  deviceId: string,
): Promise<EmulatorSession> {
  return useEmulatorStore.getState().startSession(worktree, deviceId);
}
