import { Channel } from "@tauri-apps/api/core";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { create } from "zustand";

import {
  commands,
  type HostSetupPackage,
  type MachineTask,
  type RemoteTerminalEvent,
} from "@/bindings";
import { currentTerminalConfig } from "@/config/config-store";
import { errorMessage } from "@/lib/error-message";
import { unwrapRemote } from "@/remote/remote-result";
import {
  terminalFontFamily,
  terminalFontsReady,
} from "@/terminal/terminal-appearance";
import { resolveTerminalTheme } from "@/terminal/terminal-color-schemes";
import { createResizeSender } from "@/terminal/terminal-resize-sender";
import { remoteCopy as copy } from "@/ui-copy/remote";

type ShellPhase = "connecting" | "connected" | "stopping" | "ended" | "failed";

interface ShellState {
  phase: ShellPhase;
  error?: string;
  mayDisconnect: boolean;
}

interface Session {
  attach: (parent: HTMLDivElement) => () => void;
  disconnect: () => Promise<boolean>;
  dispose: () => void;
}

const sessions = new Map<string, Session>();
const INPUT_CHUNK_BYTES = 64 * 1024;

export const useRemoteShells = create<{
  status: Record<string, ShellState | undefined>;
}>(() => ({
  status: {},
}));

function report(id: string, status: ShellState | undefined) {
  useRemoteShells.setState((s) => ({ status: { ...s.status, [id]: status } }));
}

type OpenShell = (
  cols: number,
  rows: number,
  output: Channel<RemoteTerminalEvent>,
) => ReturnType<typeof commands.remoteHostTerminalOpen>;

export const remoteHostShellId = (hostId: string) => `host:${hostId}`;
export const remoteSetupShellId = (alias: string) => `setup:${alias}`;

interface TerminalOptions {
  onExit?: (ok: boolean) => void;
  scrollback?: number;
}

function createSession(
  id: string,
  parent: HTMLDivElement,
  openShell: OpenShell,
  options?: TerminalOptions,
): Session {
  const settings = currentTerminalConfig();
  const term = new Terminal({
    fontFamily: terminalFontFamily(settings.fontFamily),
    fontSize: settings.fontSize,
    scrollback: options?.scrollback ?? settings.scrollback,
    theme: resolveTerminalTheme(settings),
    macOptionIsMeta: settings.macOptionIsMeta,
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  const node = document.createElement("div");
  node.className = "size-full";
  // Open only in the visible pane: xterm needs the pane's dimensions and font metrics.
  parent.append(node);
  term.open(node);
  fit.fit();
  term.focus();

  let sessionId: string | null = null;
  let ended = false;
  let disposed = false;
  let closing = false;
  let confirm = 0;
  let sent = 0;
  let acknowledging = false;
  let input = "";
  let writing = false;
  let inputBuffer: Uint8Array<ArrayBuffer> | undefined;
  const utf8 = new TextEncoder();

  const resize = createResizeSender(async ({ cols, rows }) => {
    if (!sessionId || ended || closing || disposed) return false;
    await unwrapRemote(commands.remoteTerminalResize(sessionId, cols, rows));
    return true;
  });

  const fitVisible = () => {
    if (!node.isConnected || !node.clientWidth || !node.clientHeight) return;
    fit.fit();
    resize({ cols: term.cols, rows: term.rows });
  };

  const ack = async () => {
    if (!sessionId || acknowledging || closing || disposed || sent >= confirm)
      return;
    acknowledging = true;
    try {
      while (sessionId && !disposed && !closing && sent < confirm) {
        const seq = confirm;
        await unwrapRemote(commands.remoteTerminalAck(sessionId, seq));
        sent = seq;
      }
    } catch (error) {
      if (!ended && !disposed && !closing)
        report(id, {
          phase: "failed",
          error: errorMessage(error),
          mayDisconnect: true,
        });
    } finally {
      acknowledging = false;
    }
  };

  const channel = new Channel<RemoteTerminalEvent>((event) => {
    if (disposed) return;
    if (event.kind === "data") {
      term.write(Uint8Array.from(event.bytes), () => {
        confirm = Math.max(confirm, event.seq);
        void ack();
      });
    } else {
      ended = true;
      const ok = !closing && event.code === 0;
      report(
        id,
        closing || event.code === 0
          ? { phase: "ended", mayDisconnect: false }
          : {
              phase: "failed",
              mayDisconnect: false,
              error: copy.shellTransportExit(event.code),
            },
      );
      options?.onExit?.(ok);
    }
  });

  const drain = async () => {
    if (writing) return;
    writing = true;
    try {
      while (input && sessionId && !ended && !closing && !disposed) {
        // The command caps one input at 64 KiB. encodeInto does not cut an emoji or CJK character in half.
        const boundary =
          input.length <= INPUT_CHUNK_BYTES / 3
            ? input.length
            : utf8.encodeInto(
                input,
                (inputBuffer ??= new Uint8Array(INPUT_CHUNK_BYTES)),
              ).read;
        const chunk = input.slice(0, boundary);
        input = input.slice(boundary);
        await unwrapRemote(commands.remoteTerminalWrite(sessionId, chunk));
      }
    } catch (error) {
      input = "";
      if (!ended && !disposed && !closing)
        report(id, {
          phase: "failed",
          error: errorMessage(error),
          mayDisconnect: true,
        });
    } finally {
      writing = false;
    }
  };
  const inputListener = term.onData((data) => {
    if (!sessionId || ended || closing || disposed) return;
    input += data;
    void drain();
  });

  const disconnect = async () => {
    if (disposed || ended) return true;
    if (closing) return false;
    closing = true;
    report(id, { phase: "stopping", mayDisconnect: false });
    if (!sessionId) return false;
    try {
      await unwrapRemote(commands.remoteTerminalClose(sessionId));
      ended = true;
      if (!disposed) report(id, { phase: "ended", mayDisconnect: false });
      return true;
    } catch (error) {
      closing = false;
      if (!disposed && !ended) {
        report(id, {
          phase: "failed",
          error: errorMessage(error),
          mayDisconnect: true,
        });
        void ack();
      }
      return false;
    }
  };

  report(id, { phase: "connecting", mayDisconnect: true });
  void unwrapRemote(openShell(term.cols, term.rows, channel)).then(
    async (opened) => {
      sessionId = opened;
      if (closing || disposed) {
        try {
          await unwrapRemote(commands.remoteTerminalClose(opened));
          ended = true;
          if (!disposed) report(id, { phase: "ended", mayDisconnect: false });
        } catch (error) {
          closing = false;
          if (!disposed && !ended)
            report(id, {
              phase: "failed",
              error: errorMessage(error),
              mayDisconnect: true,
            });
        }
        return;
      }
      if (!ended) report(id, { phase: "connected", mayDisconnect: true });
      void ack();
      if (!ended) fitVisible();
    },
    (error: unknown) => {
      if (!disposed)
        report(id, {
          phase: closing ? "ended" : "failed",
          error: closing ? undefined : errorMessage(error),
          mayDisconnect: false,
        });
      if (!disposed) options?.onExit?.(false);
    },
  );
  void terminalFontsReady().then(() => {
    if (!disposed) fitVisible();
  });

  return {
    attach(slot) {
      if (node.parentNode !== slot) slot.append(node);
      const observer = new ResizeObserver(fitVisible);
      observer.observe(slot);
      fitVisible();
      return () => {
        observer.disconnect();
        if (node.parentNode === slot) node.remove();
      };
    },
    disconnect,
    dispose() {
      void disconnect();
      disposed = true;
      inputListener.dispose();
      term.dispose();
      node.remove();
    },
  };
}

async function connectShell(
  id: string,
  parent: HTMLDivElement,
  openShell: OpenShell,
  options?: TerminalOptions,
) {
  const prior = sessions.get(id);
  const status = useRemoteShells.getState().status[id];
  if (
    status?.phase === "connecting" ||
    status?.phase === "connected" ||
    status?.phase === "stopping"
  ) {
    return false;
  }
  // A write/ACK failure can leave the transport attached. Reconnect owns
  // this cleanup now that the pane does not expose a separate detach action.
  if (prior && status?.mayDisconnect) {
    if (!(await prior.disconnect()) || sessions.get(id) !== prior) return false;
  }
  if (!parent.isConnected) return false;
  prior?.dispose();
  sessions.set(id, createSession(id, parent, openShell, options));
  return true;
}

export function connectRemoteHostShell(hostId: string, parent: HTMLDivElement) {
  return connectShell(remoteHostShellId(hostId), parent, (cols, rows, output) =>
    commands.remoteHostTerminalOpen(hostId, cols, rows, output),
  );
}

export function connectRemoteSetupShell(
  alias: string,
  packages: HostSetupPackage[],
  parent: HTMLDivElement,
  onExit: (ok: boolean) => void,
) {
  return connectShell(
    remoteSetupShellId(alias),
    parent,
    (cols, rows, output) =>
      commands.remoteHostSetupOpenInstall(alias, packages, cols, rows, output),
    { onExit, scrollback: 0 },
  );
}

/** A visible terminal that installs or signs in on a machine. */
export function connectRemoteMachineShell(
  alias: string,
  task: MachineTask,
  parent: HTMLDivElement,
  onExit: (ok: boolean) => void,
) {
  return connectShell(
    remoteSetupShellId(alias),
    parent,
    (cols, rows, output) =>
      commands.remoteMachineTerminal(alias, task, cols, rows, output),
    { onExit, scrollback: 0 },
  );
}

export function attachRemoteShell(id: string, parent: HTMLDivElement) {
  return sessions.get(id)?.attach(parent);
}

export function forgetRemoteShell(id: string) {
  sessions.get(id)?.dispose();
  sessions.delete(id);
  report(id, undefined);
}
