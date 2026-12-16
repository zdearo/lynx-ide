import type { SurfaceSize } from "./surface-types";

export const SURFACE_MAX_WIDTH = 4096;
export const SURFACE_MAX_HEIGHT = 2560;
export const SURFACE_MIN_SCALE = 1;
export const SURFACE_SCALE_DEBOUNCE_MS = 150;
export const SURFACE_PIXEL_BUDGET = 8 * 1024 * 1024;

export interface SurfaceScaleDemand {
  width: number;
  height: number;
  desiredScale: number;
  active: boolean;
  visible: boolean;
}

interface NormalizedDemand {
  width: number;
  height: number;
  basePixels: number;
  desiredScale: number;
  active: boolean;
  visible: boolean;
}

interface CoordinatorEntry {
  demand: SurfaceScaleDemand;
  listener: (scale: number) => void;
  scale: number;
}

export function limitSurfaceSize(size: SurfaceSize): SurfaceSize {
  return {
    width:
      size.width > 0
        ? Math.min(SURFACE_MAX_WIDTH, Math.round(size.width))
        : size.width,
    height:
      size.height > 0
        ? Math.min(SURFACE_MAX_HEIGHT, Math.round(size.height))
        : size.height,
  };
}

export function normalizeDisplayScale(scale: number): number {
  if (!Number.isFinite(scale) || scale <= 0) return SURFACE_MIN_SCALE;
  return scale;
}

export function visualSurfaceScale(
  displayWidth: number,
  displayHeight: number,
  viewWidth: number,
  viewHeight: number,
  devicePixelRatio: number,
): number {
  if (
    !Number.isFinite(displayWidth) ||
    !Number.isFinite(displayHeight) ||
    !Number.isFinite(viewWidth) ||
    !Number.isFinite(viewHeight) ||
    displayWidth <= 0 ||
    displayHeight <= 0 ||
    viewWidth <= 0 ||
    viewHeight <= 0
  ) {
    return SURFACE_MIN_SCALE;
  }
  const ratio = Math.max(displayWidth / viewWidth, displayHeight / viewHeight);
  const dpr = normalizeDisplayScale(devicePixelRatio);
  const scale = ratio * dpr;
  if (!Number.isFinite(scale) || scale <= 0) return SURFACE_MIN_SCALE;
  return Math.max(SURFACE_MIN_SCALE, scale);
}

export function desiredSurfaceScale(
  width: number,
  height: number,
  displayScale: number,
): number {
  const size = limitSurfaceSize({
    width: Math.max(1, width),
    height: Math.max(1, height),
  });
  const maxScale = maxScaleForSize(size.width, size.height);
  const raw = normalizeDisplayScale(displayScale);
  return Math.max(SURFACE_MIN_SCALE, Math.min(maxScale, raw));
}

export function allocateSurfaceScales(
  demands: readonly SurfaceScaleDemand[],
  budgetPixels: number = SURFACE_PIXEL_BUDGET,
): number[] {
  const normalized = demands.map(normalizeDemand);
  const scales = normalized.map(() => SURFACE_MIN_SCALE);
  const visible = normalized
    .map((demand, index) => ({ demand, index }))
    .filter(({ demand }) => demand.visible);
  if (visible.length === 0) return scales;

  const budget =
    Number.isFinite(budgetPixels) && budgetPixels > 0
      ? budgetPixels
      : SURFACE_PIXEL_BUDGET;
  const totalBase = visible.reduce(
    (sum, { demand }) => sum + demand.basePixels,
    0,
  );
  let remainingExtra = Math.max(0, budget - totalBase);

  const allocate = (
    group: readonly { demand: NormalizedDemand; index: number }[],
    extra: number,
  ): number => {
    if (group.length === 0 || extra <= 0) return 0;
    const base = group.reduce((sum, { demand }) => sum + demand.basePixels, 0);
    const available = base + extra;
    let maxScale = SURFACE_MIN_SCALE;
    let desiredCost = 0;
    for (const { demand } of group) {
      if (demand.desiredScale > maxScale) maxScale = demand.desiredScale;
      desiredCost +=
        demand.basePixels * demand.desiredScale * demand.desiredScale;
    }
    if (available >= desiredCost) {
      let used = 0;
      for (const { demand, index } of group) {
        const scale = quantizeScaleDown(demand.desiredScale);
        scales[index] = scale;
        used += demand.basePixels * (scale * scale - 1);
      }
      return used;
    }
    let low = SURFACE_MIN_SCALE;
    let high = maxScale;
    for (let step = 0; step < 36; step += 1) {
      const middle = (low + high) / 2;
      let cost = 0;
      for (const { demand } of group) {
        const scale = Math.min(demand.desiredScale, middle);
        cost += demand.basePixels * scale * scale;
      }
      if (cost <= available) low = middle;
      else high = middle;
    }
    let used = 0;
    for (const { demand, index } of group) {
      const scale = quantizeScaleDown(Math.min(demand.desiredScale, low));
      scales[index] = scale;
      used += demand.basePixels * (scale * scale - 1);
    }
    return used;
  };

  const active = visible.filter(({ demand }) => demand.active);
  const inactive = visible.filter(({ demand }) => !demand.active);
  remainingExtra = Math.max(
    0,
    remainingExtra - allocate(active, remainingExtra),
  );
  allocate(inactive, remainingExtra);
  return scales;
}

export class SurfaceScaleCoordinator {
  private readonly entries = new Map<symbol, CoordinatorEntry>();

  register(
    key: symbol,
    demand: SurfaceScaleDemand,
    listener: (scale: number) => void,
  ): number {
    const existing = this.entries.get(key);
    if (existing) {
      existing.demand = demand;
      existing.listener = listener;
    } else {
      this.entries.set(key, {
        demand,
        listener,
        scale: SURFACE_MIN_SCALE,
      });
    }
    this.recompute(key);
    return this.entries.get(key)?.scale ?? SURFACE_MIN_SCALE;
  }

  remove(key: symbol): void {
    if (!this.entries.delete(key)) return;
    this.recompute();
  }

  private recompute(own?: symbol): void {
    const entries = [...this.entries.entries()];
    const allocations = allocateSurfaceScales(
      entries.map(([, entry]) => entry.demand),
    );
    const notifications: {
      key: symbol;
      entry: CoordinatorEntry;
      scale: number;
    }[] = [];
    entries.forEach(([key, entry], index) => {
      const scale = allocations[index] ?? SURFACE_MIN_SCALE;
      if (Math.abs(entry.scale - scale) <= 1e-6) return;
      entry.scale = scale;
      if (key !== own) notifications.push({ key, entry, scale });
    });
    for (const { key, entry, scale } of notifications) {
      if (this.entries.get(key) !== entry) continue;
      entry.listener(scale);
    }
  }
}

export const surfaceScaleCoordinator = new SurfaceScaleCoordinator();

function normalizeDemand(demand: SurfaceScaleDemand): NormalizedDemand {
  const size = limitSurfaceSize({
    width: Math.max(1, demand.width),
    height: Math.max(1, demand.height),
  });
  const maxScale = maxScaleForSize(size.width, size.height);
  const desiredScale = Math.max(
    SURFACE_MIN_SCALE,
    Math.min(maxScale, normalizeDisplayScale(demand.desiredScale)),
  );
  return {
    width: size.width,
    height: size.height,
    basePixels: size.width * size.height,
    desiredScale,
    active: demand.active,
    visible: demand.visible,
  };
}

function maxScaleForSize(width: number, height: number): number {
  const byWidth = SURFACE_MAX_WIDTH / width;
  const byHeight = SURFACE_MAX_HEIGHT / height;
  const limit = Math.min(byWidth, byHeight);
  return Math.max(SURFACE_MIN_SCALE, Math.floor(limit * 1000) / 1000);
}

function quantizeScaleDown(scale: number): number {
  const quantized = Math.floor(scale * 1000) / 1000;
  return Math.max(SURFACE_MIN_SCALE, quantized);
}
