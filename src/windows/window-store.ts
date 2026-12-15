import { create } from "zustand";

import { windowClient } from "@/windows/window-api";
import {
  isAppWindowLabel,
  MAIN_WINDOW_LABEL,
  windowLabelFromEnvironment,
} from "@/windows/window-identity";
import { ownerOfClaim, windowInfoOf } from "@/windows/window-ownership";
import {
  abortWindowReady,
  afterSecondaryWindowRelease,
  afterSecondaryWindowReleaseFailed,
  afterWindowMove,
  afterWindowMoveFailed,
  beforeWindowMove,
  confirmWindowReady,
  prepareWindowReception,
  windowSnapshotChanged,
} from "@/windows/window-transfer";
import type {
  WindowClaim,
  WindowInfo,
  WindowSnapshot,
} from "@/windows/window-types";

export type {
  WindowClaim,
  WindowClaimKind,
  WindowInfo,
  WindowSnapshot,
} from "@/windows/window-types";

interface WindowState {
  /** This window's own label (`main` or `work-<uuid>`). */
  label: string;
  windows: WindowInfo[];
  bootstrapped: boolean;
  ready: boolean;
  error: string | null;

  /** The label of the window that owns the claim, falling back to main. */
  ownerOf: (claim: WindowClaim) => string;
  /** Moves a claim to `targetLabel`; omitting it asks the backend for a new window. */
  move: (claim: WindowClaim, targetLabel?: string) => Promise<void>;
  /** Brings the window with this label to the front. */
  focus: (label: string) => Promise<void>;

  applySnapshot: (
    snapshot: WindowSnapshot,
    options?: { adoptLabel?: boolean },
  ) => void;
  bootstrap: () => Promise<void>;
  markReady: () => Promise<void>;
  refresh: () => Promise<void>;
  release: () => Promise<void>;
  shutdown: () => void;
}

let stopListening: (() => void) | null = null;
let bootstrapPromise: Promise<void> | null = null;
let readyPromise: Promise<void> | null = null;
let activeMoves = 0;

const errorText = (error: unknown) =>
  error instanceof Error ? error.message : String(error);

export const useWindowStore = create<WindowState>((set, get) => ({
  label: windowLabelFromEnvironment(),
  windows: [],
  bootstrapped: false,
  ready: false,
  error: null,

  ownerOf: (claim) => ownerOfClaim(get().windows, claim),

  async move(claim, targetLabel) {
    const target = targetLabel ?? null;
    const source = get().label;
    activeMoves += 1;
    try {
      await beforeWindowMove(claim, target, source);
      try {
        const moved = await windowClient.move(claim, target);
        const snapshot = await afterWindowMove(claim, target, source, moved);
        get().applySnapshot(snapshot, { adoptLabel: true });
      } catch (error) {
        await afterWindowMoveFailed(claim, target, source).catch(
          () => undefined,
        );
        throw error;
      }
    } finally {
      activeMoves -= 1;
    }
  },

  async focus(label) {
    await windowClient.focus(label);
  },

  applySnapshot(snapshot, options = {}) {
    const label =
      options.adoptLabel && isAppWindowLabel(snapshot.label)
        ? snapshot.label
        : get().label;
    set({
      label,
      windows: snapshot.windows,
      error: null,
    });
    windowSnapshotChanged(snapshot.windows);
  },

  async bootstrap() {
    if (get().bootstrapped) return;
    if (bootstrapPromise) return bootstrapPromise;
    bootstrapPromise = (async () => {
      // A retry replaces any listener left by an interrupted earlier attempt.
      stopListening?.();
      stopListening = null;
      stopListening = await windowClient.listen((snapshot) => {
        // A move in flight applies its own snapshot after the destination confirms.
        if (activeMoves > 0) {
          windowSnapshotChanged(snapshot.windows);
          return;
        }
        get().applySnapshot(
          { label: get().label, windows: snapshot.windows },
          { adoptLabel: false },
        );
      });
      const snapshot = await windowClient.snapshot();
      get().applySnapshot(snapshot, { adoptLabel: true });
      const label = get().label;
      await prepareWindowReception(
        label,
        snapshot.windows
          .map((window) => window.label)
          .filter((candidate) => candidate !== label),
      );
      set({ bootstrapped: true, error: null });
    })().catch((error) => {
      stopListening?.();
      stopListening = null;
      set({
        error: errorText(error),
        bootstrapped: false,
        ready: false,
      });
      throw error;
    });
    try {
      await bootstrapPromise;
    } finally {
      bootstrapPromise = null;
    }
  },

  async markReady() {
    if (get().ready) return;
    if (readyPromise) return readyPromise;
    if (!get().bootstrapped) {
      const error = new Error("Window bootstrap has not completed");
      set({ error: error.message, ready: false });
      throw error;
    }
    readyPromise = (async () => {
      const label = get().label;
      try {
        const snapshot = await windowClient.ready(label);
        await confirmWindowReady(label, snapshot);
        get().applySnapshot(snapshot, { adoptLabel: true });
        set({ ready: true, error: null });
      } catch (error) {
        await abortWindowReady(label, errorText(error)).catch(() => undefined);
        set({ error: errorText(error), ready: false });
        throw error;
      }
    })().finally(() => {
      readyPromise = null;
    });
    return readyPromise;
  },

  async refresh() {
    const snapshot = await windowClient.snapshot();
    get().applySnapshot(snapshot, { adoptLabel: true });
  },

  async release() {
    const label = get().label;
    try {
      const snapshot = await windowClient.release(label);
      await afterSecondaryWindowRelease(label, snapshot);
      get().applySnapshot(snapshot, { adoptLabel: true });
    } catch (error) {
      await afterSecondaryWindowReleaseFailed(label).catch(() => undefined);
      throw error;
    }
  },

  shutdown() {
    stopListening?.();
    stopListening = null;
    bootstrapPromise = null;
    readyPromise = null;
    set({ bootstrapped: false, ready: false, error: null });
  },
}));

export function currentWindowLabel(): string {
  return useWindowStore.getState().label;
}

export function isMainWindow(): boolean {
  return currentWindowLabel() === MAIN_WINDOW_LABEL;
}

export function windowNumberOf(
  windows: readonly WindowInfo[],
  label: string,
): number | undefined {
  return windowInfoOf(windows, label)?.number;
}

/** Test helper: drops the module-level listener and returns the store to its idle state. */
export function resetWindowStoreForTests(): void {
  stopListening?.();
  stopListening = null;
  bootstrapPromise = null;
  readyPromise = null;
  activeMoves = 0;
  useWindowStore.setState({
    label: windowLabelFromEnvironment(),
    windows: [],
    bootstrapped: false,
    ready: false,
    error: null,
  });
}
