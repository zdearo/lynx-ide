import { decodeSurfaceFrame, responseBytes } from "./surface-frame";
import { SurfaceInputQueue } from "./surface-input-queue";
import { requestSurfaceFrame, requestSurfaceView } from "./surface-ipc";
import {
  desiredSurfaceScale,
  limitSurfaceSize,
  normalizeDisplayScale,
  SURFACE_MIN_SCALE,
  surfaceScaleCoordinator,
  type SurfaceScaleDemand,
} from "./surface-resolution";
import type {
  SurfaceFrame,
  SurfaceInput,
  SurfaceSize,
  SurfaceViewRequest,
} from "./surface-types";

export interface SurfaceEnvironment {
  page: number;
  active: boolean;
  visible: boolean;
  viewport: SurfaceSize | null;
  layout: SurfaceSize;
  displayScale: number;
  inViewport: boolean;
  documentVisible: boolean;
}

const MAX_FPS = 60;
const INACTIVE_FPS = 10;
const MIN_FPS = 5;
const ADAPT_INTERVAL_MS = 250;
const MAX_IDLE_DELAY_MS = 100;
const ERROR_BACKOFF_START_MS = 250;
const ERROR_BACKOFF_MAX_MS = 2_000;
const RASTER_TOLERANCE_MS = 1.5;
const MAX_VIEW_RETRIES = 3;
const VIEW_RETRY_BASE_MS = 250;
const VIEW_RETRY_MAX_MS = 2_000;

interface PendingFrame extends SurfaceFrame {
  decodeMs: number;
}

type PageViewOwner = symbol;

interface PageViewTask {
  owner: PageViewOwner;
  view: SurfaceViewRequest;
  releaseOwner: boolean;
  onSuccess?: () => void;
  onFailure?: () => void;
}

interface PageViewChannel {
  inFlight: boolean;
  queue: PageViewTask[];
}

interface PageViewSubmitOptions {
  claim: boolean;
  releaseOwner?: boolean;
  onSuccess?: () => void;
  onFailure?: () => void;
}

const pageViewOwners = new Map<number, PageViewOwner>();
const pageViewChannels = new Map<number, PageViewChannel>();

function submitPageView(
  page: number,
  owner: PageViewOwner,
  view: SurfaceViewRequest,
  options: PageViewSubmitOptions,
): boolean {
  if (options.claim) {
    pageViewOwners.set(page, owner);
  } else if (pageViewOwners.get(page) !== owner) {
    return false;
  }
  let channel = pageViewChannels.get(page);
  if (!channel) {
    channel = { inFlight: false, queue: [] };
    pageViewChannels.set(page, channel);
  }
  const task: PageViewTask = {
    owner,
    view,
    releaseOwner: options.releaseOwner === true,
    onSuccess: options.onSuccess,
    onFailure: options.onFailure,
  };
  const tail = channel.queue[channel.queue.length - 1];
  if (tail && tail.owner === owner && tail.view.page === view.page) {
    channel.queue[channel.queue.length - 1] = task;
  } else {
    channel.queue.push(task);
  }
  pumpPageView(page, channel);
  return true;
}

function pumpPageView(page: number, channel: PageViewChannel): void {
  if (channel.inFlight) return;
  while (channel.queue.length > 0) {
    const task = channel.queue.shift();
    if (!task) break;
    if (pageViewOwners.get(page) !== task.owner) continue;
    channel.inFlight = true;
    void requestSurfaceView(task.view)
      .then(() => {
        if (pageViewOwners.get(page) === task.owner) task.onSuccess?.();
      })
      .catch(() => {
        if (pageViewOwners.get(page) === task.owner) task.onFailure?.();
      })
      .finally(() => {
        channel.inFlight = false;
        if (
          task.releaseOwner &&
          pageViewOwners.get(page) === task.owner &&
          !channel.queue.some((queued) => queued.owner === task.owner)
        ) {
          pageViewOwners.delete(page);
        }
        if (channel.queue.length === 0) {
          if (pageViewChannels.get(page) === channel) {
            pageViewChannels.delete(page);
          }
          return;
        }
        pumpPageView(page, channel);
      });
    return;
  }
  if (pageViewChannels.get(page) === channel) pageViewChannels.delete(page);
}

function ownsPageView(page: number, owner: PageViewOwner): boolean {
  return pageViewOwners.get(page) === owner;
}

/**
 * Owns one page surface: view registration, binary frame pulling and canvas painting, adaptive
 * frame pacing, visibility pausing, input order and cleanup. One instance belongs to one
 * BrowserSurface, so several surfaces never share timers, sequences, queues or canvases.
 */
export class SurfaceRuntime {
  private readonly canvas: HTMLCanvasElement;
  private readonly context: CanvasRenderingContext2D | null;
  private readonly inputs = new SurfaceInputQueue();
  private readonly env: SurfaceEnvironment;
  private readonly viewOwner: PageViewOwner = Symbol("surface-view");
  private readonly scaleKey: symbol = Symbol("surface-scale");
  private disposed = false;
  private running = false;
  private raf = 0;
  private generation = 0;
  private inFlight = false;
  private pending: PendingFrame | null = null;
  private lastSequence: number | null = null;
  private lastRequestAt = 0;
  private nextRequestAt = 0;
  private emptyStreak = 0;
  private errorBackoffMs = 0;
  private targetFps = MAX_FPS;
  private averageCostMs = 0;
  private lastAdaptAt = 0;
  private lastSize: SurfaceSize | null = null;
  private lastScale = SURFACE_MIN_SCALE;
  private allocatedScale = SURFACE_MIN_SCALE;
  private lastSyncedView = "";
  private desiredView: SurfaceViewRequest | null = null;
  private hadView = false;
  private viewRetryAttempts = 0;
  private viewRetryKey = "";
  private viewRetryTimer: ReturnType<typeof setTimeout> | null = null;
  private focusPage: number | null = null;
  private focusFocused = false;

  constructor(page: number, canvas: HTMLCanvasElement) {
    this.canvas = canvas;
    this.context = canvas.getContext("2d");
    this.env = {
      page,
      active: false,
      visible: false,
      viewport: null,
      layout: { width: 0, height: 0 },
      displayScale: 1,
      inViewport: true,
      documentVisible: true,
    };
    this.clearCanvas();
  }

  update(next: Partial<SurfaceEnvironment>): void {
    if (this.disposed) return;
    const previousPage = this.env.page;
    const previousRunning = this.running;
    const previousActive = this.env.active;
    const previousSize = this.resolvedSize();
    const previousScale = this.allocatedScale;
    let pageChanged = false;
    if (next.page !== undefined && next.page !== previousPage) {
      this.changePage(next.page);
      pageChanged = true;
    }
    if (next.active !== undefined) this.env.active = next.active;
    if (next.visible !== undefined) this.env.visible = next.visible;
    if (next.viewport !== undefined) this.env.viewport = next.viewport;
    if (next.layout !== undefined) this.env.layout = next.layout;
    if (next.displayScale !== undefined) {
      this.env.displayScale = normalizeDisplayScale(next.displayScale);
    }
    if (next.inViewport !== undefined) this.env.inViewport = next.inViewport;
    if (next.documentVisible !== undefined) {
      this.env.documentVisible = next.documentVisible;
    }
    const becameActive = !previousActive && this.env.active;

    const size = this.resolvedSize();
    if (size) this.lastSize = size;
    const nextScale = this.syncResolutionScale(size);
    this.allocatedScale = nextScale;
    if (size) this.lastScale = nextScale;
    const sizeChanged = !sameSize(previousSize, size);
    const scaleChanged = !sameScale(previousScale, nextScale);
    const running = this.computeRunning();
    if (this.running && !running) {
      this.stopLoop();
      this.cancelFrameRequest();
    }
    if ((sizeChanged || scaleChanged) && running) this.cancelFrameRequest();
    this.running = running;

    if (
      pageChanged ||
      sizeChanged ||
      scaleChanged ||
      running !== previousRunning
    ) {
      this.emptyStreak = 0;
      this.errorBackoffMs = 0;
      this.nextRequestAt = 0;
    }
    this.syncView();
    if (running) {
      this.startLoop();
      if (
        pageChanged ||
        sizeChanged ||
        scaleChanged ||
        !previousRunning ||
        becameActive
      ) {
        this.wake();
      }
    }
  }

  sendInput(input: SurfaceInput): void {
    if (!this.env.active || !this.env.visible) return;
    this.sendInputTo(this.env.page, input);
  }

  sendInputTo(page: number, input: SurfaceInput): void {
    if (this.disposed || !isValidPage(page)) return;
    this.inputs.enqueue(page, input);
    if (page === this.env.page && this.running) this.wake();
  }

  sendFocus(focused: boolean): void {
    if (this.disposed || !isValidPage(this.env.page)) return;
    const page = this.env.page;
    if (this.focusPage === page && this.focusFocused === focused) return;
    const previousPage = this.focusPage;
    const previousFocused = this.focusFocused;
    this.focusPage = page;
    this.focusFocused = focused;
    if (
      previousPage !== null &&
      previousPage !== page &&
      previousFocused &&
      isValidPage(previousPage)
    ) {
      this.inputs.enqueue(previousPage, { kind: "focus", focused: false });
    }
    this.inputs.enqueue(page, { kind: "focus", focused });
  }

  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    surfaceScaleCoordinator.remove(this.scaleKey);
    this.stopLoop();
    this.cancelFrameRequest();
    this.resetViewRetry();
    if (
      this.focusFocused &&
      this.focusPage !== null &&
      isValidPage(this.focusPage)
    ) {
      this.focusFocused = false;
      this.inputs.enqueue(this.focusPage, { kind: "focus", focused: false });
    }
    this.inputs.close();
    if (this.hadView && this.lastSize && isValidPage(this.env.page)) {
      this.releaseView({
        page: this.env.page,
        width: this.lastSize.width,
        height: this.lastSize.height,
        scale: this.lastScale,
        visible: false,
        fps: 1,
      });
    }
    this.desiredView = null;
    this.clearCanvas();
  }

  private changePage(page: number): void {
    const oldPage = this.env.page;
    this.stopLoop();
    this.cancelFrameRequest();
    this.resetViewRetry();
    if (
      this.focusFocused &&
      this.focusPage !== null &&
      isValidPage(this.focusPage)
    ) {
      this.inputs.enqueue(this.focusPage, { kind: "focus", focused: false });
    }
    this.focusFocused = false;
    this.focusPage = null;
    if (this.hadView && isValidPage(oldPage) && this.lastSize) {
      this.releaseView({
        page: oldPage,
        width: this.lastSize.width,
        height: this.lastSize.height,
        scale: this.lastScale,
        visible: false,
        fps: 1,
      });
    }
    this.env.page = page;
    this.running = false;
    this.lastSequence = null;
    this.pending = null;
    this.lastSyncedView = "";
    this.desiredView = null;
    this.hadView = false;
    this.emptyStreak = 0;
    this.errorBackoffMs = 0;
    this.nextRequestAt = 0;
    this.targetFps = MAX_FPS;
    this.averageCostMs = 0;
    this.lastAdaptAt = 0;
    this.clearCanvas();
  }

  private computeRunning(): boolean {
    return (
      isValidPage(this.env.page) &&
      this.env.visible &&
      this.env.inViewport &&
      this.env.documentVisible &&
      this.resolvedSize() !== null
    );
  }

  private maxFps(): number {
    return this.env.active ? MAX_FPS : INACTIVE_FPS;
  }

  private effectiveFps(): number {
    return clampInt(this.targetFps, MIN_FPS, this.maxFps());
  }

  private resolvedSize(): SurfaceSize | null {
    return normalizeSize(this.env.viewport ?? this.env.layout);
  }

  private syncResolutionScale(size: SurfaceSize | null): number {
    if (this.disposed || !size || !isValidPage(this.env.page)) {
      surfaceScaleCoordinator.remove(this.scaleKey);
      return SURFACE_MIN_SCALE;
    }
    const visible =
      this.env.visible &&
      this.env.inViewport &&
      this.env.documentVisible &&
      isValidPage(this.env.page);
    const demand: SurfaceScaleDemand = {
      width: size.width,
      height: size.height,
      desiredScale: desiredSurfaceScale(
        size.width,
        size.height,
        this.env.displayScale,
      ),
      active: this.env.active,
      visible,
    };
    return surfaceScaleCoordinator.register(this.scaleKey, demand, (scale) =>
      this.applyAllocatedScale(scale),
    );
  }

  private applyAllocatedScale(scale: number): void {
    if (this.disposed) return;
    if (sameScale(this.allocatedScale, scale)) return;
    this.allocatedScale = scale;
    const size = this.resolvedSize();
    if (!size) return;
    this.lastScale = scale;
    if (this.running) this.cancelFrameRequest();
    this.emptyStreak = 0;
    this.errorBackoffMs = 0;
    this.nextRequestAt = 0;
    this.syncView();
    if (this.running) {
      this.startLoop();
      this.wake();
    }
  }

  private syncView(): void {
    if (this.disposed || !isValidPage(this.env.page)) return;
    const page = this.env.page;
    const size = this.resolvedSize();
    let view: SurfaceViewRequest;
    if (!size) {
      if (!this.hadView || !this.lastSize) return;
      view = {
        page,
        width: this.lastSize.width,
        height: this.lastSize.height,
        scale: this.lastScale,
        visible: false,
        fps: 1,
      };
    } else {
      this.lastSize = size;
      const scale = this.allocatedScale;
      this.lastScale = scale;
      const visible = this.running;
      view = {
        page,
        width: size.width,
        height: size.height,
        scale,
        visible,
        fps: visible ? this.effectiveFps() : 1,
      };
    }
    const key = viewKey(view);
    if (key === this.lastSyncedView) return;
    const claim = !this.hadView;
    this.lastSyncedView = key;
    this.desiredView = view;
    this.hadView = true;
    this.resetViewRetry();
    this.submitView(view, claim);
  }

  private submitView(view: SurfaceViewRequest, claim: boolean): void {
    submitPageView(view.page, this.viewOwner, view, {
      claim,
      onSuccess: () => {
        if (this.isCurrentDesired(view)) this.resetViewRetry();
      },
      onFailure: () => {
        if (!this.disposed && this.isCurrentDesired(view)) {
          this.scheduleViewRetry(view);
        }
      },
    });
  }

  private releaseView(view: SurfaceViewRequest): void {
    submitPageView(view.page, this.viewOwner, view, {
      claim: false,
      releaseOwner: true,
    });
  }

  private isCurrentDesired(view: SurfaceViewRequest): boolean {
    if (this.disposed || view.page !== this.env.page) return false;
    return viewKey(view) === this.lastSyncedView;
  }

  private scheduleViewRetry(view: SurfaceViewRequest): void {
    if (
      !this.isCurrentDesired(view) ||
      !ownsPageView(view.page, this.viewOwner)
    )
      return;
    const key = viewKey(view);
    if (this.viewRetryKey !== key) {
      this.viewRetryKey = key;
      this.viewRetryAttempts = 0;
    }
    if (this.viewRetryAttempts >= MAX_VIEW_RETRIES) return;
    this.viewRetryAttempts += 1;
    const delay = Math.min(
      VIEW_RETRY_MAX_MS,
      VIEW_RETRY_BASE_MS * 2 ** (this.viewRetryAttempts - 1),
    );
    if (this.viewRetryTimer !== null) clearTimeout(this.viewRetryTimer);
    this.viewRetryTimer = setTimeout(() => {
      this.viewRetryTimer = null;
      if (this.disposed || !this.isCurrentDesired(view)) return;
      if (!ownsPageView(view.page, this.viewOwner)) return;
      const current = this.desiredView;
      if (!current || !this.isCurrentDesired(current)) return;
      this.submitView(current, false);
    }, delay);
  }

  private resetViewRetry(): void {
    if (this.viewRetryTimer !== null) {
      clearTimeout(this.viewRetryTimer);
      this.viewRetryTimer = null;
    }
    this.viewRetryAttempts = 0;
    this.viewRetryKey = "";
  }

  private startLoop(): void {
    if (this.raf !== 0 || !this.running || this.disposed) return;
    this.raf = requestAnimationFrame(this.onAnimationFrame);
  }

  private stopLoop(): void {
    if (this.raf === 0) return;
    cancelAnimationFrame(this.raf);
    this.raf = 0;
  }

  private cancelFrameRequest(): void {
    this.generation += 1;
    this.pending = null;
    this.nextRequestAt = 0;
  }

  private wake(): void {
    if (this.disposed || !this.running) return;
    this.emptyStreak = 0;
    this.errorBackoffMs = 0;
    if (!this.pending && !this.inFlight) this.nextRequestAt = 0;
  }

  private onAnimationFrame = (now: number): void => {
    this.raf = 0;
    if (this.disposed || !this.running) return;
    this.raf = requestAnimationFrame(this.onAnimationFrame);
    if (this.pending !== null) this.drawPending(now);
    if (
      !this.inFlight &&
      this.pending === null &&
      now + RASTER_TOLERANCE_MS >= this.nextRequestAt
    ) {
      this.requestFrame(now);
    }
  };

  private requestFrame(now: number): void {
    if (this.disposed || !this.running || this.inFlight) return;
    const page = this.env.page;
    if (!isValidPage(page)) return;
    const generation = this.generation;
    const after = this.lastSequence ?? 0;
    this.inFlight = true;
    this.lastRequestAt = now;
    this.nextRequestAt = Number.POSITIVE_INFINITY;
    void requestSurfaceFrame(page, after)
      .then((response) => {
        if (this.disposed) return;
        if (generation !== this.generation || this.env.page !== page) {
          if (this.running) this.nextRequestAt = 0;
          return;
        }
        if (!this.running) return;
        this.errorBackoffMs = 0;
        let bytes: Uint8Array | null;
        try {
          bytes = responseBytes(response);
        } catch {
          bytes = null;
        }
        if (!bytes || bytes.byteLength === 0) {
          this.noteNoFrame(performance.now());
          return;
        }
        const decodeStart = performance.now();
        let frame: SurfaceFrame | null;
        try {
          frame = decodeSurfaceFrame(bytes);
        } catch {
          frame = null;
        }
        const decodeMs = performance.now() - decodeStart;
        if (!frame) {
          this.noteNoFrame(performance.now());
          return;
        }
        if (this.lastSequence !== null && frame.sequence <= this.lastSequence) {
          this.noteNoFrame(performance.now());
          return;
        }
        this.lastSequence = frame.sequence;
        this.emptyStreak = 0;
        this.pending = { ...frame, decodeMs };
        this.nextRequestAt = this.lastRequestAt + this.currentFrameInterval();
      })
      .catch(() => {
        if (this.disposed) return;
        if (generation !== this.generation || this.env.page !== page) {
          if (this.running) this.nextRequestAt = 0;
          return;
        }
        if (!this.running) return;
        this.errorBackoffMs =
          this.errorBackoffMs === 0
            ? ERROR_BACKOFF_START_MS
            : Math.min(ERROR_BACKOFF_MAX_MS, this.errorBackoffMs * 2);
        this.nextRequestAt = performance.now() + this.errorBackoffMs;
      })
      .finally(() => {
        this.inFlight = false;
      });
  }

  private noteNoFrame(now: number): void {
    this.emptyStreak = Math.min(this.emptyStreak + 1, 12);
    this.nextRequestAt =
      now + Math.max(this.currentFrameInterval(), this.idleDelay());
  }

  private idleDelay(): number {
    const interval = this.currentFrameInterval();
    return Math.min(
      MAX_IDLE_DELAY_MS,
      interval * (1 + this.emptyStreak * 0.25),
    );
  }

  private drawPending(now: number): void {
    const pending = this.pending;
    if (!pending) return;
    this.pending = null;
    const drawStart = performance.now();
    try {
      this.drawFrame(pending);
    } catch {
      // A frame that cannot be painted is dropped; the next one arrives after the retry.
    }
    const drawMs = performance.now() - drawStart;
    this.adaptFps(pending.decodeMs + drawMs, now);
    this.nextRequestAt = Math.max(
      performance.now(),
      this.lastRequestAt + this.currentFrameInterval(),
    );
  }

  private adaptFps(costMs: number, now: number): void {
    if (!this.env.active) return;
    if (now - this.lastAdaptAt < ADAPT_INTERVAL_MS) return;
    this.lastAdaptAt = now;
    this.averageCostMs =
      this.averageCostMs === 0
        ? costMs
        : this.averageCostMs * 0.75 + costMs * 0.25;
    const maxFps = this.maxFps();
    const minimumInterval = Math.max(1000 / maxFps, this.averageCostMs * 3);
    const affordable = clampInt(
      Math.floor(1000 / minimumInterval),
      MIN_FPS,
      maxFps,
    );
    let next = this.targetFps;
    if (affordable < this.targetFps) {
      next = Math.max(affordable, this.targetFps - 6);
    } else if (affordable > this.targetFps) {
      next = Math.min(affordable, this.targetFps + 2);
    }
    next = clampInt(next, MIN_FPS, maxFps);
    if (next === this.targetFps) return;
    this.targetFps = next;
    this.syncView();
  }

  private currentFrameInterval(): number {
    return 1000 / this.effectiveFps();
  }

  private drawFrame(frame: SurfaceFrame): void {
    if (!this.context) return;
    if (
      this.canvas.width !== frame.width ||
      this.canvas.height !== frame.height
    ) {
      this.canvas.width = frame.width;
      this.canvas.height = frame.height;
    }
    const image = imageDataOf(frame);
    this.context.putImageData(image, 0, 0);
  }

  private clearCanvas(): void {
    if (this.context) {
      this.context.clearRect(0, 0, this.canvas.width, this.canvas.height);
    }
    if (this.canvas.width !== 1 || this.canvas.height !== 1) {
      this.canvas.width = 1;
      this.canvas.height = 1;
    }
  }
}

function imageDataOf(frame: SurfaceFrame): ImageData {
  const { width, height, pixels } = frame;
  const buffer = pixels.buffer;
  if (buffer instanceof ArrayBuffer) {
    const data = new Uint8ClampedArray(
      buffer,
      pixels.byteOffset,
      pixels.byteLength,
    ) as Uint8ClampedArray<ArrayBuffer>;
    return new ImageData(data, width, height);
  }
  const data = new Uint8ClampedArray(pixels.byteLength);
  data.set(pixels);
  return new ImageData(data as Uint8ClampedArray<ArrayBuffer>, width, height);
}

function viewKey(view: SurfaceViewRequest): string {
  return `${view.page}:${view.width}:${view.height}:${view.scale}:${view.visible ? 1 : 0}:${view.fps}`;
}

function normalizeSize(size: SurfaceSize): SurfaceSize | null {
  if (!Number.isFinite(size.width) || !Number.isFinite(size.height)) {
    return null;
  }
  if (size.width <= 0 || size.height <= 0) return null;
  const limited = limitSurfaceSize(size);
  return { width: limited.width, height: limited.height };
}

function sameSize(
  left: SurfaceSize | null,
  right: SurfaceSize | null,
): boolean {
  return (
    left !== null &&
    right !== null &&
    left.width === right.width &&
    left.height === right.height
  );
}

function sameScale(left: number, right: number): boolean {
  return Math.abs(left - right) <= 0.0005;
}

function clampInt(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) return min;
  return Math.max(min, Math.min(max, Math.round(value)));
}

function isValidPage(page: number): boolean {
  return Number.isSafeInteger(page) && page >= 0;
}
