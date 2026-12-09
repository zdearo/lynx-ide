import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { createTerminalViewport } from "@/terminal/terminal-viewport";

describe("Team terminal viewport", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("waits for the last change but does not wait again for an identical event", () => {
    const viewport = createTerminalViewport();
    const camera = { x: 0, y: 0, zoom: 1 };
    viewport.update(camera);
    expect(viewport.settled()).toBe(true);

    camera.x = 100;
    viewport.update(camera);
    vi.advanceTimersByTime(70);
    expect(viewport.settled()).toBe(false);

    viewport.update(camera);
    vi.advanceTimersByTime(30);
    expect(viewport.settled()).toBe(true);

    camera.zoom = 0.75;
    viewport.update(camera);
    vi.advanceTimersByTime(80);
    camera.y = 25;
    viewport.update(camera);
    vi.advanceTimersByTime(35);
    expect(viewport.settled()).toBe(false);
    vi.advanceTimersByTime(65);
    expect(viewport.settled()).toBe(true);
  });

  it("does not block another Team and cancels its timer on teardown", () => {
    const first = createTerminalViewport();
    const second = createTerminalViewport();
    first.update({ x: 0, y: 0, zoom: 1 });
    first.update({ x: 5, y: 0, zoom: 1 });

    expect(first.settled()).toBe(false);
    expect(second.settled()).toBe(true);
    first.reset();
    expect(first.settled()).toBe(true);
    expect(vi.getTimerCount()).toBe(0);
  });
});
