import { expect, it, vi } from "vitest";
import {
  allocateSurfaceScales,
  desiredSurfaceScale,
  SurfaceScaleCoordinator,
  visualSurfaceScale,
} from "./surface-resolution";

const demand = {
  width: 1600,
  height: 1000,
  desiredScale: 2,
  active: false,
  visible: true,
};

it("combines card zoom and monitor density without changing CSS dimensions", () => {
  expect(visualSurfaceScale(1200, 675, 960, 540, 2)).toBe(2.5);
  expect(visualSurfaceScale(480, 270, 960, 540, 2)).toBe(1);
  expect(visualSurfaceScale(0, 0, 960, 540, 2)).toBe(1);
});

it("keeps the physical frame inside both protocol limits at fractional scales", () => {
  for (const [width, height] of [
    [1920, 1080],
    [1440, 1920],
    [4096, 2560],
  ] as const) {
    const scale = desiredSurfaceScale(width, height, 4);
    expect(Math.ceil(width * scale)).toBeLessThanOrEqual(4096);
    expect(Math.ceil(height * scale)).toBeLessThanOrEqual(2560);
    expect(desiredSurfaceScale(width, height, 0.5)).toBe(1);
  }
});

it("reserves native resolution for visible pages before prioritizing the active page", () => {
  expect(
    allocateSurfaceScales(
      [
        demand,
        { ...demand, active: true },
        { ...demand, active: true, visible: false },
      ],
      8_000_000,
    ),
  ).toEqual([1, 2, 1]);
});

it("returns resolution to a visible page when the focused page closes", () => {
  const coordinator = new SurfaceScaleCoordinator();
  const notify = vi.fn();
  const focused = Symbol();
  expect(coordinator.register(Symbol(), demand, notify)).toBe(2);
  coordinator.register(focused, { ...demand, active: true }, vi.fn());
  expect(notify.mock.lastCall?.[0]).toBeLessThan(2);
  coordinator.remove(focused);
  expect(notify).toHaveBeenLastCalledWith(2);
});
