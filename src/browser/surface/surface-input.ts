import type { SurfaceEditCommand, SurfaceSize } from "./surface-types";
import {
  SURFACE_MODIFIER_ALT,
  SURFACE_MODIFIER_CTRL,
  SURFACE_MODIFIER_META,
  SURFACE_MODIFIER_SHIFT,
} from "./surface-types";

export interface SurfaceModifierState {
  shiftKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  metaKey: boolean;
}

export function surfaceModifiers(event: SurfaceModifierState): number {
  let mask = 0;
  if (event.shiftKey) mask |= SURFACE_MODIFIER_SHIFT;
  if (event.ctrlKey) mask |= SURFACE_MODIFIER_CTRL;
  if (event.altKey) mask |= SURFACE_MODIFIER_ALT;
  if (event.metaKey) mask |= SURFACE_MODIFIER_META;
  return mask;
}

/**
 * Maps a viewport point in client coordinates to the surface's logical page coordinates.
 * The canvas rectangle includes camera transforms, while the view size is untransformed;
 * dividing by the transformed rectangle keeps coordinates correct under camera zoom, and
 * multiplying by a fixed viewport keeps them correct when the page view is not the box size.
 */
export function surfacePoint(
  canvas: HTMLCanvasElement,
  view: SurfaceSize,
  clientX: number,
  clientY: number,
): { x: number; y: number } {
  const rect = canvas.getBoundingClientRect();
  const viewWidth = view.width > 0 ? view.width : rect.width;
  const viewHeight = view.height > 0 ? view.height : rect.height;
  const x =
    rect.width > 0 ? ((clientX - rect.left) / rect.width) * viewWidth : 0;
  const y =
    rect.height > 0 ? ((clientY - rect.top) / rect.height) * viewHeight : 0;
  return { x: Math.round(x), y: Math.round(y) };
}

export function surfaceWheelDelta(
  event: WheelEvent,
  viewHeight: number,
): { deltaX: number; deltaY: number } {
  const unit =
    event.deltaMode === 1 ? 100 : event.deltaMode === 2 ? viewHeight : 1;
  return {
    deltaX: Math.round(-event.deltaX * unit),
    deltaY: Math.round(-event.deltaY * unit),
  };
}

export function surfaceEditCommand(
  event: KeyboardEvent,
): SurfaceEditCommand | null {
  const primary = event.ctrlKey || event.metaKey;
  if (!primary || event.altKey) return null;
  const letter = shortcutLetter(event);
  if (letter === null) return null;
  const shift = event.shiftKey;
  switch (letter) {
    case "c":
      return shift ? null : "copy";
    case "x":
      return shift ? null : "cut";
    case "v":
      return shift ? null : "paste";
    case "a":
      return shift ? null : "selectAll";
    case "z":
      return shift ? "redo" : "undo";
    case "y":
      return shift ? null : "redo";
    default:
      return null;
  }
}

function shortcutLetter(event: KeyboardEvent): string | null {
  if (event.key.length === 1) {
    const lower = event.key.toLowerCase();
    if (lower >= "a" && lower <= "z") return lower;
  }
  if (event.code.length === 4 && event.code.startsWith("Key")) {
    const lower = event.code.slice(3).toLowerCase();
    if (lower >= "a" && lower <= "z") return lower;
  }
  return null;
}

export function mouseButtonOf(
  button: number,
): "left" | "middle" | "right" | null {
  switch (button) {
    case 0:
      return "left";
    case 1:
      return "middle";
    case 2:
      return "right";
    default:
      return null;
  }
}
