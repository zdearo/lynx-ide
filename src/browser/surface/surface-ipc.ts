import { invoke } from "@tauri-apps/api/core";

import type { SurfaceInput, SurfaceViewRequest } from "./surface-types";

export async function requestSurfaceView(
  view: SurfaceViewRequest,
): Promise<void> {
  const result = await invoke<unknown>("browser_surface_view", {
    page: view.page,
    width: view.width,
    height: view.height,
    scale: view.scale,
    visible: view.visible,
    fps: view.fps,
  });
  throwIfIpcError(result);
}

export async function requestSurfaceFrame(
  page: number,
  after: number,
): Promise<unknown> {
  const result = await invoke<unknown>("browser_surface_frame", {
    page,
    after,
  });
  return unwrapIpcResponse(result);
}

export async function requestSurfaceInput(
  page: number,
  input: SurfaceInput,
): Promise<void> {
  const result = await invoke<unknown>("browser_surface_input", {
    page,
    input,
  });
  throwIfIpcError(result);
}

interface IpcResultLike {
  status: "ok" | "error";
  data?: unknown;
  error?: unknown;
}

function isIpcResult(value: unknown): value is IpcResultLike {
  if (typeof value !== "object" || value === null || !("status" in value)) {
    return false;
  }
  const status = (value as { status?: unknown }).status;
  return status === "ok" || status === "error";
}

function unwrapIpcResponse(result: unknown): unknown {
  if (!isIpcResult(result)) return result;
  if (result.status === "error") throw new Error(ipcErrorText(result.error));
  return result.data;
}

function throwIfIpcError(result: unknown): void {
  if (isIpcResult(result) && result.status === "error") {
    throw new Error(ipcErrorText(result.error));
  }
}

function ipcErrorText(error: unknown): string {
  if (typeof error === "object" && error !== null && "message" in error) {
    return String((error as { message: unknown }).message);
  }
  return String(error);
}
