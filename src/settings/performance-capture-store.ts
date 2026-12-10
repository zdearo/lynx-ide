import { create } from "zustand";

import { commands, type PerformanceStatus } from "@/bindings";
import { useConfigStore } from "@/config/config-store";
import { errorMessage } from "@/lib/error-message";
import {
  flushPerformanceProbe,
  syncPerformanceProbe,
} from "@/settings/performance-probe";
import { copy } from "@/ui-copy";

const text = copy.settings.performance;
type Notice = { message: string; detail?: string };
type Operation = "load" | "start" | "stop" | "save" | "discard" | "copy";
type Result = Promise<Notice | undefined>;
type IsCurrent = () => boolean;

interface PerformanceCaptureState {
  enabled: boolean;
  status?: PerformanceStatus;
  operation?: Operation;
  feedback?: Notice;
  initialize: () => Result;
  start: () => Result;
  stop: () => Result;
  exportReport: () => Result;
  stopAndExport: () => Result;
  discard: () => Result;
  copyConnection: () => Result;
  applyEnabled: (enabled: boolean) => void;
}

/** Install only in the main window. Enabling the footer does not start recording. */
export function watchPerformanceCaptureSettings() {
  const read = (state: ReturnType<typeof useConfigStore.getState>) =>
    state.snapshot?.config.performance.enabled === true;
  const apply = (enabled: boolean) =>
    usePerformanceCaptureStore.getState().applyEnabled(enabled);
  apply(read(useConfigStore.getState()));
  return useConfigStore.subscribe((state, previous) => {
    if (read(state) !== read(previous)) apply(read(state));
  });
}

/** Only fixed localhost URLs and a shell-safe token may enter the copied command. */
export function liveConnectionCommand(
  url: string,
  token: string,
  windows: boolean,
) {
  const match = /^http:\/\/127\.0\.0\.1:([1-9]\d{0,4})\/v1\/live$/.exec(url);
  if (
    !match ||
    match[0] !== url ||
    Number(match[1]) > 65535 ||
    token.length < 20 ||
    token.length > 256 ||
    /[^a-zA-Z0-9_-]/.test(token)
  ) {
    throw new Error(text.connectionInvalid);
  }
  const header = `header = "Authorization: Bearer ${token}"`;
  // Keep the credential in curl's stdin, not in the curl process arguments.
  const command = windows
    ? `'${header}' | curl.exe`
    : `printf '%s\\n' '${header}' | curl`;
  return `${command} --disable --config - --noproxy 127.0.0.1 --no-buffer --fail --silent --show-error "${url}"`;
}

/** Settings and the global status bar have one owner for the native recorder. */
export const usePerformanceCaptureStore = create<PerformanceCaptureState>(
  (set, get) => {
    let epoch = 0;

    function accept(status: PerformanceStatus) {
      syncPerformanceProbe(status);
      set({ status });
    }

    async function run(
      operation: Operation,
      failed: string,
      action: (isCurrent: IsCurrent) => Result,
    ): Result {
      if (!get().enabled || get().operation) return;
      const token = epoch;
      const isCurrent = () => get().enabled && epoch === token;
      set({ operation, feedback: undefined });
      let feedback: Notice | undefined;
      try {
        feedback = await action(isCurrent);
      } catch (error) {
        feedback = { message: failed, detail: errorMessage(error) };
      } finally {
        set({
          operation: undefined,
          feedback: isCurrent() ? feedback : undefined,
        });
        if (!isCurrent() && get().enabled) void get().initialize();
      }
      return isCurrent() ? feedback : undefined;
    }

    async function stopCapture(isCurrent: IsCurrent) {
      await flushPerformanceProbe();
      if (!isCurrent()) return;
      const next = await commands.performanceSetActive(false);
      if (next.status === "error") throw next.error;
      if (!isCurrent()) return;
      accept(next.data);
      return next.data;
    }

    async function save(isCurrent: IsCurrent): Result {
      if (get().status?.active) await flushPerformanceProbe();
      if (!isCurrent()) return;
      const result = await commands.performanceExport();
      if (result.status === "error") throw result.error;
      if (!result.data || !isCurrent()) return;
      const status = get().status;
      if (status && !status.active) accept({ ...status, hasData: false });
      return { message: text.saved };
    }

    return {
      enabled: false,
      applyEnabled: (enabled) => {
        if (enabled === get().enabled) return;
        epoch++;
        if (enabled) {
          set({ enabled });
          void get().initialize();
        } else {
          const generation = get().status?.generation ?? 0;
          syncPerformanceProbe({ active: false, generation, hasData: false });
          set({ enabled, status: undefined, feedback: undefined });
        }
      },
      initialize: () => {
        if (get().status) return Promise.resolve(undefined);
        return run("load", text.statusFailed, async (isCurrent) => {
          const status = await commands.performanceStatus();
          if (isCurrent()) accept(status);
          return undefined;
        });
      },
      start: () => {
        const status = get().status;
        // Don't overwrite a stopped capture before it has been saved or discarded.
        if (!status || status.active || status.hasData)
          return Promise.resolve(undefined);
        return run("start", text.changeFailed, async (isCurrent) => {
          const next = await commands.performanceSetActive(true);
          if (next.status === "error") throw next.error;
          if (isCurrent()) accept(next.data);
          return undefined;
        });
      },
      stop: () => {
        if (!get().status?.active) return Promise.resolve(undefined);
        return run("stop", text.changeFailed, async (isCurrent) => {
          await stopCapture(isCurrent);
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
        return run("stop", text.changeFailed, async (isCurrent) => {
          const status = await stopCapture(isCurrent);
          if (!status) return;
          if (!status.hasData) return { message: text.empty };
          set({ operation: "save" });
          try {
            return await save(isCurrent);
          } catch (error) {
            return { message: text.exportFailed, detail: errorMessage(error) };
          }
        });
      },
      discard: () => {
        const status = get().status;
        if (!status || status.active || !status.hasData)
          return Promise.resolve(undefined);
        return run("discard", text.discardFailed, async (isCurrent) => {
          const next = await commands.performanceDiscard(status.generation);
          if (next.status === "error") throw next.error;
          if (isCurrent()) accept(next.data);
          return undefined;
        });
      },
      copyConnection: () => {
        const capture = get().status;
        if (!capture?.active) return Promise.resolve(undefined);
        return run("copy", text.connectionCopyFailed, async (isCurrent) => {
          const stillRecording = () => {
            const status = get().status;
            return (
              isCurrent() &&
              status?.active &&
              status.generation === capture.generation
            );
          };
          if (/Linux/.test(navigator.userAgent)) {
            const copied = await commands.performanceCopyLiveConnection(
              capture.generation,
            );
            if (!stillRecording()) return;
            if (copied.status === "error") throw copied.error;
            return {
              message: copied.data
                ? text.connectionCopied
                : text.connectionUnavailable,
            };
          }
          const command = commands
            .performanceLiveConnection()
            .then((connection) => {
              if (!stillRecording() || !connection) return null;
              return liveConnectionCommand(
                connection.url,
                connection.token,
                /Windows/.test(navigator.userAgent),
              );
            });
          const clipboard = navigator.clipboard;
          if (
            typeof ClipboardItem !== "undefined" &&
            typeof clipboard?.write === "function"
          ) {
            // WebKit must see the write during the actual click. Let the
            // ClipboardItem receive its bytes when the native call responds.
            const data = command.then((value) => {
              if (value === null) throw new Error(text.connectionUnavailable);
              return new Blob([value], { type: "text/plain" });
            });
            // A platform can reject before consuming this representation.
            void data.catch(() => {});
            const [source, write] = await Promise.allSettled([
              command,
              clipboard.write([new ClipboardItem({ "text/plain": data })]),
            ]);
            if (!stillRecording()) return;
            if (source.status === "rejected") throw source.reason;
            if (source.value === null)
              return { message: text.connectionUnavailable };
            if (write.status === "rejected") throw write.reason;
          } else {
            const value = await command;
            if (!stillRecording()) return;
            if (value === null) return { message: text.connectionUnavailable };
            await clipboard.writeText(value);
          }
          return { message: text.connectionCopied };
        });
      },
    };
  },
);
