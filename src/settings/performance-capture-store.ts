import { create } from "zustand";

import { commands, type PerformanceStatus } from "@/bindings";
import { errorMessage } from "@/lib/error-message";
import {
  flushPerformanceProbe,
  syncPerformanceProbe,
} from "@/settings/performance-probe";
import { copy } from "@/ui-copy";

const text = copy.settings.performance;
type Notice = { message: string; detail?: string };
type Operation = "load" | "start" | "stop" | "save" | "discard";
type Result = Promise<Notice | undefined>;

interface PerformanceCaptureState {
  status?: PerformanceStatus;
  operation?: Operation;
  feedback?: Notice;
  initialize: () => Result;
  start: () => Result;
  stop: () => Result;
  exportReport: () => Result;
  stopAndExport: () => Result;
  discard: () => Result;
}

/** Settings and the global status bar have one owner for the native recorder. */
export const usePerformanceCaptureStore = create<PerformanceCaptureState>(
  (set, get) => {
    function accept(status: PerformanceStatus) {
      syncPerformanceProbe(status);
      set({ status });
    }

    async function run(
      operation: Operation,
      failed: string,
      action: () => Promise<Notice | undefined>,
    ): Result {
      if (get().operation) return;
      set({ operation, feedback: undefined });
      let feedback: Notice | undefined;
      try {
        feedback = await action();
      } catch (error) {
        feedback = { message: failed, detail: errorMessage(error) };
      } finally {
        set({ operation: undefined, feedback });
      }
      return feedback;
    }

    async function stopCapture() {
      await flushPerformanceProbe();
      const next = await commands.performanceSetActive(false);
      if (next.status === "error") throw next.error;
      accept(next.data);
      return next.data;
    }

    async function save(): Result {
      if (get().status?.active) await flushPerformanceProbe();
      const result = await commands.performanceExport();
      if (result.status === "error") throw result.error;
      if (!result.data) return;
      const status = get().status;
      if (status && !status.active) accept({ ...status, hasData: false });
      return { message: text.saved };
    }

    return {
      initialize: () => {
        if (get().status) return Promise.resolve(undefined);
        return run("load", text.statusFailed, async () => {
          accept(await commands.performanceStatus());
          return undefined;
        });
      },
      start: () => {
        const status = get().status;
        // Don't overwrite a stopped capture before it has been saved or discarded.
        if (!status || status.active || status.hasData)
          return Promise.resolve(undefined);
        return run("start", text.changeFailed, async () => {
          const next = await commands.performanceSetActive(true);
          if (next.status === "error") throw next.error;
          accept(next.data);
          return undefined;
        });
      },
      stop: () => {
        if (!get().status?.active) return Promise.resolve(undefined);
        return run("stop", text.changeFailed, async () => {
          await stopCapture();
          return undefined;
        });
      },
      exportReport: () => {
        const status = get().status;
        if (!status || (!status.active && !status.hasData))
          return Promise.resolve(undefined);
        return run("save", text.exportFailed, save);
      },
      stopAndExport: () => {
        if (!get().status?.active) return Promise.resolve(undefined);
        return run("stop", text.changeFailed, async () => {
          const status = await stopCapture();
          if (!status.hasData) return { message: text.empty };
          set({ operation: "save" });
          try {
            return await save();
          } catch (error) {
            return { message: text.exportFailed, detail: errorMessage(error) };
          }
        });
      },
      discard: () => {
        const status = get().status;
        if (!status || status.active || !status.hasData)
          return Promise.resolve(undefined);
        return run("discard", text.discardFailed, async () => {
          const next = await commands.performanceDiscard(status.generation);
          if (next.status === "error") throw next.error;
          accept(next.data);
          return undefined;
        });
      },
    };
  },
);
