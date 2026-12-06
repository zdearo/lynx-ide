import { memo, useCallback, useEffect, useLayoutEffect, useRef } from "react";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { commands, type TerminalConfig } from "@/bindings";
import {
  currentTerminalConfig,
  useTerminalConfig,
} from "@/config/config-store";
import { cn } from "@/lib/utils";
import { unwrap } from "@/lib/ipc-result";
import {
  terminalFontFamily,
  terminalFontsReady,
} from "@/terminal/terminal-appearance";
import { resolveTerminalTheme } from "@/terminal/terminal-color-schemes";
import { createResizeSender } from "@/terminal/terminal-resize-sender";
import {
  webglBudget,
  type WebglRendererSlot,
} from "@/terminal/terminal-renderer";
import { RestoreNotice } from "@/terminal/RestoreNotice";
import { useTerminalStore } from "@/terminal/terminal-store";
import { terminalExitHub } from "@/terminal/terminal-event-hub";
import { attachTerminalOutput } from "@/terminal/terminal-output-stream";
import { TerminalStreamGate } from "@/terminal/terminal-stream-gate";
import { TerminalWriteQueue } from "@/terminal/terminal-write-queue";
import { queueTerminalFrame } from "@/terminal/terminal-frame-queue";
import { TerminalHosts, type Hosted } from "@/terminal/terminal-registry";
import { terminalReveal } from "@/terminal/terminal-reveal";
import {
  canUseTerminalSurface,
  guardTerminalInput,
} from "@/terminal/terminal-input";

interface TerminalViewProps {
  terminalId: string;
  /** Only the visible terminal is fitted and focused. */
  active: boolean;
  /** Whether this terminal takes the keyboard when it is shown: of several open at once, only the picked one does. */
  focused?: boolean;
  /** Whether the terminal is on the team's screen now. Coming back asks for its GPU renderer again, so it counts as seen. */
  inView?: boolean;
  /** A node is being dragged to a new size: the screen follows it, and the process gets the size a few times meanwhile. */
  resizeLive?: boolean;
  onExit?: (exitCode: number | null) => void;
  className?: string;
}

/** While a node is being resized, the process gets the size at most this often: each size makes the agent redraw. */
const LIVE_RESIZE_MS = 120;

interface Mounted {
  terminal: Terminal;
  /** Fits the screen to its box and tells the process the size, even when it did not change. */
  refit: () => void;
  /** While a node is dragged, the screen follows every frame and the process gets the size at most every LIVE_RESIZE_MS. */
  setLiveResize: (live: boolean) => void;
  /** WebGL is attached only while this terminal is the visible one. */
  webgl: WebglRendererSlot;
  /** Whether the terminal is shown now: a terminal that is not shown does not follow the window. */
  setShown: (shown: boolean) => void;
  /** Restyle only if the settings changed while the terminal was detached. */
  restyle: (settings: TerminalConfig) => void;
  /** Whether the snapshot is applied; the GPU renderer waits for it, so the replay is drawn by the DOM view. */
  replayed: boolean;
  dispose: () => void;
}

/** Opens xterm in `container` and wires it to one backend session. */
/** The room around the text: the same at the left, and at the right where the scrollbar sits. */
const TERMINAL_PADDING_PX = 8;

// The sessions' elements and terminals, outside React: a view that unmounts only lets go of its element.
const terminalHosts = new TerminalHosts<Mounted, HTMLDivElement>(() => {
  const host = document.createElement("div");
  host.className = "size-full";
  return host;
});

/** Applies the settings to a terminal that is already made: its font, scrollback and colours. */
function restyleTerminal(terminal: Terminal, settings: TerminalConfig) {
  terminal.options.fontFamily = terminalFontFamily(settings.fontFamily);
  terminal.options.fontSize = settings.fontSize;
  terminal.options.scrollback = settings.scrollback;
  terminal.options.macOptionIsMeta = settings.macOptionIsMeta;
  terminal.options.theme = resolveTerminalTheme(settings);
}

function mountTerminal(
  container: HTMLDivElement,
  terminalId: string,
  handlers: Hosted<Mounted, HTMLDivElement>["handlers"],
): Mounted {
  const getSettings = (): TerminalConfig => currentTerminalConfig();
  const settings = getSettings();
  let appliedSettings = settings;
  const terminal = new Terminal({
    cursorBlink: true,
    fontFamily: terminalFontFamily(settings.fontFamily),
    fontSize: settings.fontSize,
    scrollback: settings.scrollback,
    macOptionIsMeta: settings.macOptionIsMeta,
    theme: resolveTerminalTheme(settings),
    // Programs pick their own colours; this keeps any text readable (WCAG AA).
    minimumContrastRatio: 4.5,
    // FitAddon keeps this much room at the right for the scrollbar: as wide as the padding on the left.
    overviewRuler: { width: TERMINAL_PADDING_PX },
  });
  const fit = new FitAddon();
  terminal.loadAddon(fit);
  // Whether the process has accepted a size yet: the attach's own size is only forced when it has not.
  let sentToProcess = false;
  const sendSize = createResizeSender((size) =>
    commands.resizeTerminal(terminalId, size.cols, size.rows).then((result) => {
      sentToProcess ||= result.status === "ok";
      return result.status === "ok";
    }),
  );
  terminal.open(container);
  // Shown on the screen now: only a shown terminal follows the window, and the others fit when they are shown again.
  let shown = false;
  // The screen's cell is measured differently by each renderer: a renderer change refits, so the columns match it.
  const webgl = webglBudget.slotFor(terminal, terminalId, () => {
    lastSize = null;
    if (!disposed && shown) requestFit(true);
  });

  // Nothing is fitted or sent before the session's snapshot is applied: mounting sends no size.
  let sized = false;
  // While a node is dragged the process gets the size at most every LIVE_RESIZE_MS, and the last one when the drag ends.
  let live = false;
  let liveTimer: ReturnType<typeof setTimeout> | null = null;
  const sendScreenSize = () => {
    if (!live) {
      sendSize({ cols: terminal.cols, rows: terminal.rows });
      return;
    }
    liveTimer ??= setTimeout(() => {
      liveTimer = null;
      sendSize({ cols: terminal.cols, rows: terminal.rows });
    }, LIVE_RESIZE_MS);
  };

  // `attaching` is the first fit of a session: the session gets the screen's size even when it is the size it has.
  let lastSize: { width: number; height: number } | null = null;
  let pendingFit: (() => void) | null = null;
  let forceFit = false;
  const fitIfVisible = (attaching = false, force = false) => {
    if (!sized || !shown) return;
    const width = container.clientWidth;
    const height = container.clientHeight;
    if (width > 0 && height > 0) {
      if (
        !attaching &&
        !force &&
        width === lastSize?.width &&
        height === lastSize.height
      ) {
        // Geometry is unchanged, but the PTY may not have accepted this size yet.
        sendScreenSize();
        return;
      }
      lastSize = { width, height };
      if (attaching && !sentToProcess) sendSize.forget();
      fit.fit();
      sendScreenSize();
    }
  };

  const requestFit = (force = false) => {
    if (!shown || !sized || disposed) return;
    if (live) {
      fitIfVisible(false, force);
      return;
    }
    forceFit ||= force;
    pendingFit ??= queueTerminalFrame(() => {
      pendingFit = null;
      const force = forceFit;
      forceFit = false;
      fitIfVisible(false, force);
    });
  };
  const cancelFit = () => {
    pendingFit?.();
    pendingFit = null;
    forceFit = false;
  };

  let disposed = false;

  // Everything written to the terminal goes through this queue, in order: the replay, the live output, the exit line.
  const output = new TerminalWriteQueue((data, done) =>
    terminal.write(data, done),
  );
  const gate = new TerminalStreamGate(output, (exitCode) => {
    const status = exitCode === null ? "" : ` with code ${exitCode}`;
    output.push(`\r\n\x1b[2m[process exited${status}]\x1b[0m\r\n`);
    handlers.onExit(exitCode);
  });

  // Exit is an event, so it is subscribed before attaching: attaching is what returns the snapshot.
  const exit = terminalExitHub.subscribe(terminalId, (payload) =>
    gate.pushExit(payload.exitCode),
  );

  // The snapshot is asked for one frame at a time: sessions asking together would decode their replays in one frame.
  let cancelAttach = () => {};
  exit.ready
    .then(
      () =>
        new Promise<void>((resolve) => {
          cancelAttach = queueTerminalFrame(resolve, "reveal");
        }),
    )
    .then(() => {
      return unwrap(
        attachTerminalOutput(terminalId, (chunk) => {
          // Output that comes after the view is gone has no screen to draw on.
          if (!disposed) gate.pushOutput(chunk);
        }),
      );
    })
    .then((snapshot) => {
      if (disposed) return;
      // The output was drawn at the session's size: the screen takes that size before replaying it, or the
      // lines wrap at the wrong column, even while the container is hidden.
      terminal.resize(snapshot.cols, snapshot.rows);
      // The screen's own size may differ from the session's; the session takes the screen's size once the replay is parsed.
      gate.attach(snapshot, () => {
        // The last piece of a replay can finish after the terminal was closed: a closed terminal sends no size.
        if (disposed) return;
        sized = true;
        fitIfVisible(true);
        mounted.replayed = true;
        handlers.onReplayed(mounted);
      });
    })
    .catch((error: unknown) => {
      if (disposed) return;
      const reason = error instanceof Error ? error.message : String(error);
      output.push(`\x1b[31m${reason}\x1b[0m\r\n`);
    });

  const releaseInputGuard = guardTerminalInput(container);
  const input = terminal.onData((data) => {
    // A dead session rejects input; there is nothing useful to do about it.
    void commands.writeTerminal(terminalId, data);
    useTerminalStore.getState().woken(terminalId);
  });
  const observer = new ResizeObserver(() => {
    requestFit();
  });
  observer.observe(container);

  // The bell is only shown: the terminal engine reports it, it plays no sound.
  const bell = terminal.onBell(() => {
    if (getSettings().bell === "visual") {
      container.classList.add("terminal-bell");
    }
  });
  const endFlash = (event: AnimationEvent) => {
    if (event.animationName === "terminal-bell") {
      container.classList.remove("terminal-bell");
    }
  };
  container.addEventListener("animationend", endFlash);

  const copyOnRelease = () => {
    if (!getSettings().copyOnSelect || !terminal.hasSelection()) return;
    // The clipboard can refuse; the selection stays, so it can still be copied by hand.
    void navigator.clipboard
      .writeText(terminal.getSelection())
      .catch(() => undefined);
  };
  container.addEventListener("mouseup", copyOnRelease);

  const mounted: Mounted = {
    terminal,
    refit: () => requestFit(true),
    restyle(next) {
      if (appliedSettings === next) return;
      appliedSettings = next;
      restyleTerminal(terminal, next);
      lastSize = null;
      requestFit(true);
    },
    setLiveResize: (next) => {
      if (next === live) return;
      live = next;
      if (next) return;
      if (liveTimer !== null) clearTimeout(liveTimer);
      liveTimer = null;
      requestFit(true);
    },
    webgl,
    setShown: (next) => {
      if (shown === next) return;
      shown = next;
      if (shown) requestFit();
      else cancelFit();
    },
    replayed: false,
    dispose() {
      disposed = true;
      cancelAttach();
      cancelFit();
      output.clear();
      if (liveTimer !== null) clearTimeout(liveTimer);
      observer.disconnect();
      releaseInputGuard();
      input.dispose();
      bell.dispose();
      container.removeEventListener("animationend", endFlash);
      container.removeEventListener("mouseup", copyOnRelease);
      exit.unsubscribe();
      webgl.dispose();
      terminal.dispose();
    },
  };
  return mounted;
}

/** Shows one backend terminal session. The session outlives the view. */
// Its parents redraw on every worktree or team change, so it re-renders only for its own props.
const LiveTerminalView = memo(TerminalViewBase);

/** A session that was open when the app quit has no process to attach to: its screen offers to restore it. */
export const TerminalView = memo(function TerminalView(
  props: TerminalViewProps,
) {
  const restorable = useTerminalStore((state) =>
    state.sessions.some((s) => s.id === props.terminalId && s.restorable),
  );
  if (restorable) {
    return (
      <RestoreNotice
        terminalId={props.terminalId}
        className={props.className}
      />
    );
  }
  return <LiveTerminalView {...props} />;
});

function TerminalViewBase({
  terminalId,
  active,
  focused = true,
  inView = true,
  resizeLive = false,
  onExit,
  className,
}: TerminalViewProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const mountedRef = useRef<Mounted | null>(null);
  const onExitRef = useRef(onExit);
  const activeRef = useRef(active);
  const focusedRef = useRef(focused);
  const settings = useTerminalConfig();
  const focusRequest = useTerminalStore((state) => state.focusRequest);
  const liveRef = useRef(resizeLive);
  // The view as the holder of its session's element: a view that unmounts lets go of it under this name.
  const holderRef = useRef<object>({});
  // The GPU request still waiting for its frame, if any.
  const gpuPending = useRef<() => void>(() => {});
  const visibleRef = useRef(false);
  const shownRef = useRef(false);
  const revealRef = useRef<ReturnType<typeof terminalReveal> | null>(null);
  const focusIfVisible = useCallback(() => {
    const slot = containerRef.current;
    if (activeRef.current && slot && canUseTerminalSurface(slot)) {
      mountedRef.current?.terminal.focus();
    }
  }, []);

  // The GPU renderer starts once the replay is parsed, in a frame of its own, and only while the terminal is shown.
  const requestGpu = useCallback((mounted: Mounted) => {
    // A context the terminal already holds comes back at once: only a new one waits its turn in the frame queue.
    if (!visibleRef.current) return;
    if (mounted.webgl.attached) {
      if (mounted.replayed && visibleRef.current) void mounted.webgl.show();
      return;
    }
    // Several requests in one commit are one: the latest replaces the one still waiting.
    gpuPending.current();
    gpuPending.current = queueTerminalFrame(() => {
      if (mounted.replayed && visibleRef.current) void mounted.webgl.show();
    });
  }, []);

  useLayoutEffect(() => {
    onExitRef.current = onExit;
    activeRef.current = active;
    focusedRef.current = focused;
  }, [onExit, active, focused]);

  useLayoutEffect(() => {
    visibleRef.current = active && inView;
    shownRef.current = active && (inView || focused);
    mountedRef.current?.webgl.setVisible(visibleRef.current);
    mountedRef.current?.setShown(shownRef.current);
  }, [active, inView, focused]);

  // Reserve space with the card; only the expensive host placement is deferred. An attached
  // terminal keeps its parser and scrollback through visibility changes and card closes.
  useLayoutEffect(() => {
    const slot = containerRef.current;
    if (!slot) return;
    const holder = holderRef.current;
    slot.setAttribute("aria-busy", "true");
    const attach = () => {
      const entry = terminalHosts.place(terminalId, holder, slot);
      entry.handlers.onExit = (code) => onExitRef.current?.(code);
      entry.handlers.onReplayed = (value) => requestGpu(value);
      if (entry.value === null) {
        entry.value = mountTerminal(entry.host, terminalId, entry.handlers);
      } else {
        // Shown again: the terminal kept its screen, and only its settings may have changed meanwhile.
        entry.value.restyle(currentTerminalConfig());
      }
      const mounted = entry.value;
      mountedRef.current = mounted;
      slot.removeAttribute("aria-busy");
      mounted.webgl.setVisible(visibleRef.current);
      mounted.setShown(shownRef.current);
      mounted.setLiveResize(liveRef.current);
      if (mounted.replayed) requestGpu(mounted);
      if (focusedRef.current) focusIfVisible();
    };
    const reveal = terminalReveal({
      isWarm: () => terminalHosts.has(terminalId),
      waitForFonts: terminalFontsReady,
      attach,
    });
    revealRef.current = reveal;
    reveal.update(shownRef.current, focusedRef.current);

    return () => {
      reveal.dispose();
      revealRef.current = null;
      slot.removeAttribute("aria-busy");
      gpuPending.current();
      // Only the element is let go: the terminal stays with its session, and keeps its GPU context until the budget needs it.
      if (terminalHosts.release(terminalId, holder)) {
        mountedRef.current?.webgl.setVisible(false);
        mountedRef.current?.setShown(false);
        // The replay and the exit may still land after this view: they reach nothing.
        const handlers = terminalHosts.entryOf(terminalId).handlers;
        handlers.onReplayed = () => {};
        handlers.onExit = () => {};
      }
      mountedRef.current = null;
    };
  }, [terminalId, requestGpu, focusIfVisible]);

  // Reprioritize pending work when the user pans or picks a different card.
  useLayoutEffect(() => {
    revealRef.current?.update(active && (inView || focused), focused);
  }, [active, inView, focused]);

  // A terminal that comes back on the screen asks for its GPU renderer again: the budget then sees it as recent.
  useEffect(() => {
    if (!inView) return;
    const mounted = mountedRef.current;
    if (mounted) requestGpu(mounted);
  }, [active, inView, requestGpu]);

  useEffect(() => {
    liveRef.current = resizeLive;
    mountedRef.current?.setLiveResize(resizeLive);
  }, [resizeLive]);

  // Settings changed while terminals are open: restyle them in place.
  useEffect(() => {
    const mounted = mountedRef.current;
    if (!mounted) return;
    mounted.restyle(settings);
  }, [settings, terminalId]);

  // Something outside (an agent row in the sidebar) wants this terminal focused.
  useEffect(() => {
    if (!active || focusRequest?.id !== terminalId) return;
    const frame = requestAnimationFrame(() => {
      if (useTerminalStore.getState().focusRequest === focusRequest) {
        focusIfVisible();
      }
    });
    return () => cancelAnimationFrame(frame);
  }, [focusRequest, active, terminalId, focusIfVisible]);

  // Active terminals can take focus immediately; fitting is coalesced separately.
  useLayoutEffect(() => {
    if (!active) return;
    mountedRef.current?.refit();
    if (focusedRef.current) focusIfVisible();
    // The DOM view is usable at once; the GPU renderer follows in a frame of its own, with the other terminals' work.
    const mounted = mountedRef.current;
    if (mounted) requestGpu(mounted);
    return undefined;
  }, [active, requestGpu, terminalId, focusIfVisible]);

  return (
    // The padding lives out here: xterm sizes itself from its parent's box and
    // would count padding on that parent as room it does not have. Its colour is
    // the terminal's, so a light scheme does not sit inside a dark frame.
    <div
      className={cn("size-full py-2 pl-2", !active && "invisible", className)}
      style={{ backgroundColor: resolveTerminalTheme(settings).background }}
    >
      {/* WebGL draws the text on a canvas, so the applied font is mirrored here for the page to read. */}
      <div
        ref={containerRef}
        className="size-full"
        data-terminal-font-family={terminalFontFamily(settings.fontFamily)}
        data-terminal-font-size={settings.fontSize}
      />
    </div>
  );
}

// A session that is gone from the list is gone for good: its terminal is disposed here, not by the view that showed it.
useTerminalStore.subscribe((state) => {
  terminalHosts.prune(new Set(state.sessions.map((session) => session.id)));
});
