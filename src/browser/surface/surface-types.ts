export const SURFACE_MODIFIER_SHIFT = 1;
export const SURFACE_MODIFIER_CTRL = 2;
export const SURFACE_MODIFIER_ALT = 4;
export const SURFACE_MODIFIER_META = 8;

export type SurfaceMouseButton = "left" | "middle" | "right";

export type SurfaceEditCommand =
  "copy" | "paste" | "cut" | "selectAll" | "undo" | "redo";

export type SurfaceInput =
  | {
      kind: "mouseMove";
      x: number;
      y: number;
      modifiers: number;
      leave: boolean;
    }
  | {
      kind: "mouseButton";
      x: number;
      y: number;
      modifiers: number;
      button: SurfaceMouseButton;
      pressed: boolean;
      clicks: number;
    }
  | {
      kind: "wheel";
      x: number;
      y: number;
      modifiers: number;
      deltaX: number;
      deltaY: number;
    }
  | {
      kind: "key";
      key: string;
      code: string;
      pressed: boolean;
      modifiers: number;
      repeat: boolean;
    }
  | { kind: "text"; text: string }
  | { kind: "focus"; focused: boolean }
  | { kind: "edit"; command: SurfaceEditCommand };

export interface SurfaceViewRequest {
  page: number;
  width: number;
  height: number;
  scale: number;
  visible: boolean;
  fps: number;
}

export interface SurfaceSize {
  width: number;
  height: number;
}

export interface SurfaceFrame {
  sequence: number;
  width: number;
  height: number;
  pixels: Uint8Array;
}
