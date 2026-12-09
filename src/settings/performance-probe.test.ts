import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { UiObservationInput } from "@/bindings";
import {
  flushPerformanceProbe,
  markPerformanceActivity,
  observePerformanceInput,
  syncPerformanceProbe,
} from "./performance-probe";

const ipc = vi.hoisted(() => ({
  performanceUiDelay: vi.fn(async () => {}),
  performanceUiObservations: vi.fn<
    (generation: number, observations: UiObservationInput[]) => Promise<void>
  >(async () => {}),
}));

vi.mock("@/bindings", () => ({ commands: ipc }));

function state(active: boolean, generation = 1) {
  return { active, generation, hasData: false };
}

let now: number;
let visibility: DocumentVisibilityState;
let changeVisibility: (() => void) | undefined;
let frameId: number;
let frames: Map<number, FrameRequestCallback>;

function atFrame(at: number) {
  now = at;
  const scheduled = [...frames.values()];
  frames.clear();
  for (const callback of scheduled) callback(at);
}

beforeEach(() => {
  vi.clearAllMocks();
  vi.useFakeTimers();
  now = 0;
  visibility = "visible";
  changeVisibility = undefined;
  frameId = 0;
  frames = new Map();
  vi.stubGlobal("performance", {
    now: () => now,
    timeOrigin: 1_800_000_000_000,
  });
  vi.stubGlobal("document", {
    get visibilityState() {
      return visibility;
    },
    addEventListener: (_type: string, fn: () => void) => {
      changeVisibility = fn;
    },
    removeEventListener: () => {
      changeVisibility = undefined;
    },
  });
  vi.stubGlobal("window", {
    setTimeout,
    clearTimeout,
    requestAnimationFrame: (fn: FrameRequestCallback) => {
      frames.set(++frameId, fn);
      return frameId;
    },
    cancelAnimationFrame: (id: number) => frames.delete(id),
  });
});

afterEach(() => {
  syncPerformanceProbe(state(false));
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe("performance capture UI observations", () => {
  it.each([40, 120])(
    "observes a %i ms gap wholly between the heartbeat's ticks",
    async (gap) => {
      syncPerformanceProbe(state(true));
      markPerformanceActivity("teamNodeExpand");
      atFrame(16);
      atFrame(16 + gap);
      await flushPerformanceProbe();

      expect(ipc.performanceUiDelay).not.toHaveBeenCalled();
      expect(ipc.performanceUiObservations).toHaveBeenCalledExactlyOnceWith(1, [
        { kind: "teamNodeExpand", durationMs: 0, ageMs: 16 + gap },
        { kind: "frameGap", durationMs: gap, ageMs: 0 },
      ]);
    },
  );

  it("reports the slowest key-to-frame opportunity and only sends timing data", async () => {
    syncPerformanceProbe(state(true, 7));
    now = 75;
    observePerformanceInput(10);
    observePerformanceInput(45);
    atFrame(91);
    now = 123;
    observePerformanceInput(performance.timeOrigin + 110);
    atFrame(140);
    expect(ipc.performanceUiObservations).not.toHaveBeenCalled();

    await flushPerformanceProbe();
    const observations = ipc.performanceUiObservations.mock.calls[0]?.[1];
    expect(ipc.performanceUiObservations.mock.calls[0]?.[0]).toBe(7);
    expect(observations).toEqual([
      { kind: "inputToFrame", durationMs: 81, ageMs: 49 },
      { kind: "frameGap", durationMs: 49, ageMs: 0 },
    ]);
  });

  it("batches repeated activity without an IPC per pan event or stream chunk", async () => {
    syncPerformanceProbe(state(true));
    for (let n = 0; n < 200; n += 1) {
      now = n;
      markPerformanceActivity("teamPan");
      markPerformanceActivity("botStream");
    }
    expect(frames.size).toBe(1);
    expect(ipc.performanceUiObservations).not.toHaveBeenCalled();
    await flushPerformanceProbe();
    expect(ipc.performanceUiObservations).toHaveBeenCalledExactlyOnceWith(1, [
      { kind: "teamPan", durationMs: 0, ageMs: 199 },
      { kind: "botStream", durationMs: 0, ageMs: 199 },
    ]);
  });

  it("automatically flushes slow samples on the heartbeat's batch cadence", async () => {
    syncPerformanceProbe(state(true));
    markPerformanceActivity("teamNodeExpand");
    atFrame(16);
    atFrame(100);
    now = 250;
    await vi.advanceTimersByTimeAsync(250);
    expect(ipc.performanceUiObservations).not.toHaveBeenCalled();

    now = 500;
    await vi.advanceTimersByTimeAsync(250);
    expect(ipc.performanceUiDelay).not.toHaveBeenCalled();
    expect(ipc.performanceUiObservations).toHaveBeenCalledExactlyOnceWith(1, [
      { kind: "teamNodeExpand", durationMs: 0, ageMs: 500 },
      { kind: "frameGap", durationMs: 84, ageMs: 400 },
    ]);
  });

  it("does not create spurious frame gaps across visibility changes", async () => {
    syncPerformanceProbe(state(true));
    observePerformanceInput(0);
    visibility = "hidden";
    changeVisibility?.();
    expect(frames.size).toBe(0);
    now = 10_000;
    markPerformanceActivity("teamPan");
    observePerformanceInput(1);
    atFrame(10_001);
    visibility = "visible";
    changeVisibility?.();
    atFrame(10_002);
    await flushPerformanceProbe();
    expect(ipc.performanceUiObservations).not.toHaveBeenCalled();
  });

  it("stops all clocks; a restarted capture cannot emit an old batch", async () => {
    syncPerformanceProbe(state(true));
    markPerformanceActivity("teamNodeExpand");
    atFrame(120);
    syncPerformanceProbe(state(false));
    expect(frames.size).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
    expect(changeVisibility).toBeUndefined();
    syncPerformanceProbe(state(true, 2));
    await flushPerformanceProbe();
    expect(ipc.performanceUiObservations).not.toHaveBeenCalled();
    now = 200;
    markPerformanceActivity("teamPan");
    await flushPerformanceProbe();
    expect(ipc.performanceUiObservations).toHaveBeenCalledExactlyOnceWith(2, [
      { kind: "teamPan", durationMs: 0, ageMs: 0 },
    ]);
  });
});
