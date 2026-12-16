import { afterEach, expect, it, vi } from "vitest";
import { decodeSurfaceFrame } from "./surface-frame";
import { surfacePoint } from "./surface-input";
import { SurfaceRuntime } from "./surface-runtime";
import { requestSurfaceFrame, requestSurfaceView } from "./surface-ipc";

vi.mock("./surface-ipc", () => ({
  requestSurfaceFrame: vi.fn(async () => new ArrayBuffer(0)),
  requestSurfaceView: vi.fn(async () => {}),
  requestSurfaceInput: vi.fn(async () => {}),
}));

afterEach(() => {
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

it("reads little-endian RGBA frames at a byte offset and rejects incomplete pixels", () => {
  const bytes = Uint8Array.of(
    99,
    1,
    1,
    0,
    0,
    1,
    0,
    0,
    0,
    1,
    0,
    0,
    0,
    255,
    0,
    0,
    255,
  ).subarray(1);
  expect(decodeSurfaceFrame(bytes)).toEqual({
    sequence: 257,
    width: 1,
    height: 1,
    pixels: bytes.subarray(12),
  });
  expect(decodeSurfaceFrame(bytes.subarray(0, 15))).toBeNull();
});

it("accounts for camera scale independently of the page viewport", () => {
  const canvas = {
    getBoundingClientRect: () => ({
      left: 40,
      top: 10,
      width: 200,
      height: 100,
    }),
  } as unknown as HTMLCanvasElement;
  expect(surfacePoint(canvas, { width: 800, height: 400 }, 90, 60)).toEqual({
    x: 200,
    y: 200,
  });
});

function surface() {
  let tick: FrameRequestCallback = () => {};
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    tick = callback;
    return 1;
  });
  vi.stubGlobal("cancelAnimationFrame", vi.fn());
  const runtime = new SurfaceRuntime(7, {
    getContext: () => null,
  } as unknown as HTMLCanvasElement);
  runtime.update({
    active: true,
    visible: true,
    layout: { width: 320, height: 240 },
  });
  return { runtime, tick: (now: number) => tick(now) };
}

it("keeps only one pending frame across a resize burst", async () => {
  const { runtime, tick } = surface();
  let finish!: (value: ArrayBuffer) => void;
  vi.mocked(requestSurfaceFrame).mockImplementationOnce(
    () =>
      new Promise<ArrayBuffer>((resolve) => {
        finish = resolve;
      }),
  );
  tick(10);
  runtime.update({ layout: { width: 400, height: 300 } });
  tick(30);
  const requests = vi.mocked(requestSurfaceFrame).mock.calls.length;
  finish(new ArrayBuffer(0));
  await vi.waitFor(() => {
    tick(100);
    expect(vi.mocked(requestSurfaceFrame).mock.calls.length).toBeGreaterThan(1);
  });
  runtime.dispose();
  expect(requests).toBe(1);
});

it("keeps a visible unfocused page live, pausing it offscreen", () => {
  const { runtime, tick } = surface();
  runtime.update({ active: false });
  tick(10);
  runtime.update({ inViewport: false });
  tick(100);
  runtime.dispose();
  expect(requestSurfaceView).toHaveBeenCalledWith(
    expect.objectContaining({ page: 7, visible: true }),
  );
  expect(requestSurfaceFrame).toHaveBeenCalledExactlyOnceWith(7, 0);
});

it("discards an old tab's response without advancing the new tab's sequence", async () => {
  const { runtime, tick } = surface();
  let finish!: (value: Uint8Array) => void;
  vi.mocked(requestSurfaceFrame).mockImplementationOnce(
    () =>
      new Promise<Uint8Array>((resolve) => {
        finish = resolve;
      }),
  );
  tick(10);
  runtime.update({ page: 8 });
  finish(Uint8Array.of(42, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 255));
  await vi.waitFor(() => {
    tick(performance.now() + 200);
    expect(requestSurfaceFrame).toHaveBeenLastCalledWith(8, 0);
  });
  runtime.dispose();
});

it("caps a visible unfocused surface at 10 FPS and releases its view on disposal", async () => {
  const { runtime } = surface();
  runtime.update({ active: false });
  await vi.waitFor(() =>
    expect(requestSurfaceView).toHaveBeenLastCalledWith(
      expect.objectContaining({ page: 7, visible: true, fps: 10 }),
    ),
  );
  runtime.dispose();
  await vi.waitFor(() =>
    expect(requestSurfaceView).toHaveBeenLastCalledWith(
      expect.objectContaining({ page: 7, visible: false }),
    ),
  );
});

it("restores the active frame budget immediately even when no frames arrive", async () => {
  const { runtime } = surface();
  runtime.update({ active: false });
  await vi.waitFor(() =>
    expect(requestSurfaceView).toHaveBeenLastCalledWith(
      expect.objectContaining({ page: 7, visible: true, fps: 10 }),
    ),
  );
  runtime.update({ active: true });
  await vi.waitFor(() =>
    expect(requestSurfaceView).toHaveBeenLastCalledWith(
      expect.objectContaining({ page: 7, visible: true, fps: 60 }),
    ),
  );
  runtime.dispose();
});

it("an old pending view cannot hide a remounted canvas for the same page", async () => {
  let finish!: () => void;
  vi.mocked(requestSurfaceView).mockImplementationOnce(
    () =>
      new Promise<void>((resolve) => {
        finish = resolve;
      }),
  );
  const old = surface();
  await vi.waitFor(() => expect(finish).toBeDefined());
  old.runtime.dispose();
  const current = surface();
  finish();
  await new Promise((resolve) => setTimeout(resolve, 30));
  expect(requestSurfaceView).toHaveBeenLastCalledWith(
    expect.objectContaining({ page: 7, visible: true, fps: 60 }),
  );
  current.runtime.dispose();
});

it("updates raster scale without resizing a fixed CSS viewport", async () => {
  const { runtime } = surface();
  const viewport = { width: 960, height: 540 };
  try {
    for (const scale of [1, 1.5, 2, 1]) {
      runtime.update({ viewport, displayScale: scale });
      await vi.waitFor(() =>
        expect(requestSurfaceView).toHaveBeenLastCalledWith(
          expect.objectContaining({
            ...viewport,
            page: 7,
            scale,
            visible: true,
          }),
        ),
      );
    }
  } finally {
    runtime.dispose();
  }
});
