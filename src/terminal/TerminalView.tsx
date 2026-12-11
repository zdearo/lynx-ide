import {
  memo,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
} from "react";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal, type IMarker } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { commands, type TerminalConfig } from "@/bindings";
import {
  currentTerminalConfig,
  useTerminalConfig,
} from "@/config/config-store";
import { cn } from "@/lib/utils";
import { unwrap } from "@/lib/ipc-result";
import { isSshWorktreeKey } from "@/remote/worktree-key";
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
import {
  nextTerminalWriteFrame,
  TerminalWriteQueue,
} from "@/terminal/terminal-write-queue";
import {
  queueTerminalFrame,
  wakeTerminalFrames,
} from "@/terminal/terminal-frame-queue";
import { holdTerminalResizeFrame } from "@/terminal/terminal-resize-frame";
import { TerminalViewport } from "@/terminal/terminal-viewport";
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
  /** A node is being dragged to a new size. */
  resizeLive?: boolean;
  onExit?: (exitCode: number | null) => void;
  className?: string;
}

const LIVE_RESIZE_MS = 120;

interface Mounted {
  terminal: Terminal;
  /** Fits the screen to its box and tells the process the size, even when it did not change. */
  refit: () => void;
  /** Marks an interactive resize and commits the last size when it ends. */
  setResizing: (resizing: boolean) => void;
  /** WebGL is attached only while this terminal is the visible one. */
  webgl: WebglRendererSlot;
  canUseGpu: () => boolean;
  syncSurface: () => boolean;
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
  inTeam: boolean,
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
  let resizeFrame: ReturnType<typeof holdTerminalResizeFrame>;
  const webgl = webglBudget.slotFor(terminal, terminalId, () => {
    resizeFrame?.dispose();
    lastSize = null;
    if (!disposed && shown) requestFit(true);
  });

  // Nothing is fitted or sent before the session's snapshot is applied: mounting sends no size.
  let sized = false;
  let replayPending = true;
  // xterm pauses painting a hidden surface. Parse a passive card's history without drawing every intermediate screen.
  // An explicit pick shows it immediately so the terminal can take focus and show incoming input.
  const syncSurface = () => {
    const hidden = inTeam && replayPending && !handlers.hasInputPriority();
    const changed = container.hidden !== hidden;
    if (changed) container.hidden = hidden;
    return changed && !hidden;
  };
  syncSurface();
  let resizing = false;
  let resizeTop: IMarker | undefined;
  let followAfterResize = false;
  let viewportFrame: number | undefined;
  const cancelViewportScroll = () => {
    if (viewportFrame === undefined) return;
    cancelAnimationFrame(viewportFrame);
    viewportFrame = undefined;
  };
  const scrollResizeViewport = (target: () => number) => {
    const buffer = terminal.buffer.active;
    const line = Math.min(target(), buffer.baseY);
    if (buffer.type !== "normal" || line < 0 || buffer.viewportY === line)
      return;
    terminal.scrollToLine(line);
    // The first scroll can still use the scrollbar position from before the resize.
    if (buffer.viewportY !== line) terminal.scrollToLine(line);
    if (buffer.viewportY === line) return;
    // xterm updates the scrollbar's range with its next render.
    viewportFrame = requestAnimationFrame(() => {
      viewportFrame = undefined;
      if (terminal.buffer.active.type === "normal" && target() >= 0)
        terminal.scrollToLine(target());
      terminal.refresh(0, terminal.rows - 1);
    });
  };
  const releaseResizeTop = (preserveTop = false) => {
    cancelViewportScroll();
    const top = resizeTop?.line;
    resizeTop?.dispose();
    resizeTop = undefined;
    if (followAfterResize)
      scrollResizeViewport(() => terminal.buffer.active.baseY);
    else if (preserveTop && top !== undefined) scrollResizeViewport(() => top);
    followAfterResize = false;
  };
  let resizeTimer: ReturnType<typeof setTimeout> | null = null;
  const sendScreenSize = () => {
    const send = () => sendSize({ cols: terminal.cols, rows: terminal.rows });
    if (!resizing) send();
    else
      resizeTimer ??= setTimeout(() => {
        resizeTimer = null;
        send();
      }, LIVE_RESIZE_MS);
  };

  const cancelResizeSend = () => {
    if (resizeTimer === null) return;
    clearTimeout(resizeTimer);
    resizeTimer = null;
  };

  // `attaching` is the first fit of a session: the session gets the screen's size even when it is the size it has.
  let lastSize: { width: number; height: number } | null = null;
  let pendingFit: (() => void) | null = null;
  let forceFit = false;
  let firstFit = true;
  const fitIfVisible = (force = false) => {
    if (!sized || !shown) return;
    const width = container.clientWidth;
    const height = container.clientHeight;
    if (width > 0 && height > 0) {
      if (
        !firstFit &&
        !force &&
        width === lastSize?.width &&
        height === lastSize.height
      ) {
        // Geometry is unchanged, but the PTY may not have accepted this size yet.
        sendScreenSize();
        return;
      }
      lastSize = { width, height };
      if (firstFit && !sentToProcess) sendSize.forget();
      firstFit = false;
      if (resizing) {
        const size = fit.proposeDimensions();
        if (size) {
          const buffer = terminal.buffer.active;
          const heightOnly = size.cols === terminal.cols;
          const hasHistory =
            buffer.type === "normal" && terminal.options.scrollback;
          if (!heightOnly || !hasHistory) {
            releaseResizeTop();
            // Without history, shrinking would drop the top rows. The card
            // clips the bottom until the application gets its final size.
            if (heightOnly && size.rows < terminal.rows) return;
          } else if (size.rows < terminal.rows && !resizeTop) {
            // Track the first visible line even if xterm trims older history.
            resizeTop = terminal.registerMarker(
              buffer.viewportY - buffer.baseY - buffer.cursorY,
            );
            followAfterResize = buffer.viewportY === buffer.baseY;
          }
          // Keep the old paint available while xterm adopts the new dimensions.
          terminal.resize(size.cols, size.rows);
          if (resizeTop) {
            cancelViewportScroll();
            const marker = resizeTop;
            scrollResizeViewport(() => marker.line);
          }
        }
      } else {
        fit.fit();
        releaseResizeTop(true);
        resizeFrame?.finish();
      }
      sendScreenSize();
    }
  };

  const queueFitTask = () => {
    // Resizing clears the canvas. Run between frames so xterm can redraw it before the next paint.
    const task = setTimeout(() => {
      pendingFit = null;
      const force = forceFit;
      forceFit = false;
      fitIfVisible(force);
    }, 0);
    pendingFit = () => clearTimeout(task);
  };

  const requestFit = (force = false) => {
    if (!shown || !sized || disposed) return;
    if (resizing && webgl.attached && !resizeFrame?.ready) {
      resizeFrame ??= holdTerminalResizeFrame(
        terminal,
        () => requestFit(),
        () => {
          resizeFrame = undefined;
        },
        () => viewportFrame === undefined,
      );
      return;
    }
    forceFit ||= force;
    if (pendingFit) return;
    if (resizing) {
      queueFitTask();
      return;
    }
    pendingFit = queueTerminalFrame(
      queueFitTask,
      () =>
        handlers.hasInputPriority()
          ? "input"
          : firstFit
            ? "reveal"
            : "background",
      () => handlers.canPrepare(),
    );
  };
  const cancelFit = () => {
    pendingFit?.();
    pendingFit = null;
    forceFit = false;
  };

  let disposed = false;

  // Everything written to the terminal goes through this queue, in order: the replay, the live output, the exit line.
  const output = new TerminalWriteQueue(
    (data, done) => terminal.write(data, done),
    nextTerminalWriteFrame,
    inTeam
      ? (run) =>
          queueTerminalFrame(run, () =>
            handlers.hasInputPriority() ? "input" : "background",
          )
      : undefined,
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

  let cancelAttach: (() => void) | null = null;
  const attachPriority = () =>
    handlers.hasInputPriority() ? "input" : "reveal";
  const reportAttachError = (error: unknown) => {
    if (disposed) return;
    replayPending = false;
    syncSurface();
    const reason = error instanceof Error ? error.message : String(error);
    output.push(`\x1b[31m${reason}\x1b[0m\r\n`);
  };
  const startStream = async () => {
    cancelAttach = null;
    try {
      const snapshot = await unwrap(
        attachTerminalOutput(terminalId, (chunk) => {
          if (!disposed) gate.pushOutput(chunk);
        }),
      );
      if (disposed) return;
      // Once subscribed, drain the snapshot and live stream in order, even if the camera moves again.
      // Waiting for idle here could buffer live output for as long as someone keeps panning.
      cancelAttach = queueTerminalFrame(() => {
        cancelAttach = null;
        // Replay at the session's size: otherwise full-screen output wraps at the wrong column.
        terminal.resize(snapshot.cols, snapshot.rows);
        gate.attach(snapshot, () => {
          if (disposed) return;
          sized = true;
          replayPending = false;
          syncSurface();
          requestFit();
          mounted.replayed = true;
          handlers.onReplayed(mounted);
        });
      }, attachPriority);
    } catch (error) {
      reportAttachError(error);
    }
  };
  void exit.ready.then(() => {
    if (disposed) return;
    cancelAttach = queueTerminalFrame(
      () => void startStream(),
      attachPriority,
      () => handlers.canPrepare(),
    );
  }, reportAttachError);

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
    setResizing: (next) => {
      if (next === resizing) return;
      resizing = next;
      cancelFit();
      if (resizing) {
        cancelViewportScroll();
        resizeFrame?.resume();
        requestFit();
      } else {
        cancelResizeSend();
        requestFit(true);
      }
    },
    webgl,
    canUseGpu: () => handlers.canUseGpu(),
    syncSurface,
    setShown: (next) => {
      if (shown === next) return;
      shown = next;
      if (!shown) {
        cancelFit();
        resizeFrame?.dispose();
        cancelResizeSend();
        releaseResizeTop();
        return;
      }
      requestFit();
      // A fit at the same size can leave the newly visible surface unpainted.
      if (sized) terminal.refresh(0, terminal.rows - 1);
    },
    replayed: false,
    dispose() {
      disposed = true;
      cancelAttach?.();
      cancelFit();
      cancelViewportScroll();
      resizeTop?.dispose();
      output.clear();
      resizeFrame?.dispose();
      cancelResizeSend();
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
  const worktree = useTerminalStore(
    (state) =>
      state.sessions.find((s) => s.id === props.terminalId && s.restorable)
        ?.worktreePath,
  );
  if (worktree) {
    return (
      <RestoreNotice
        terminalId={props.terminalId}
        remote={isSshWorktreeKey(worktree)}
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
  const viewport = useContext(TerminalViewport);
  const containerRef = useRef<HTMLDivElement>(null);
  const mountedRef = useRef<Mounted | null>(null);
  const onExitRef = useRef(onExit);
  const activeRef = useRef(active);
  const focusedRef = useRef(focused);
  const settings = useTerminalConfig();
  const focusRequest = useTerminalStore((state) => state.focusRequest);
  const resizingRef = useRef(resizeLive);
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
  const requestGpu = useCallback(
    function request(mounted: Mounted) {
      gpuPending.current();
      if (
        mountedRef.current !== mounted ||
        !mounted.replayed ||
        !mounted.canUseGpu() ||
        mounted.webgl.attached
      ) {
        return;
      }
      gpuPending.current = queueTerminalFrame(
        () => {
          const canAttach = () =>
            mounted.canUseGpu() && (!viewport || viewport.settled());
          void mounted.webgl.show(canAttach).then(() => {
            // The import can finish as a new pan starts. Retry after that pan without holding a context.
            if (
              mountedRef.current === mounted &&
              mounted.canUseGpu() &&
              viewport &&
              !viewport.settled()
            ) {
              request(mounted);
            }
          });
        },
        "background",
        viewport?.settled,
      );
    },
    [viewport],
  );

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
    if (mountedRef.current?.syncSurface() && focused) focusIfVisible();
    wakeTerminalFrames();
  }, [active, inView, focused, focusIfVisible]);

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
      entry.handlers.onReplayed = requestGpu;
      entry.handlers.canPrepare = () =>
        !activeRef.current ||
        focusedRef.current ||
        !viewport ||
        viewport.settled();
      entry.handlers.hasInputPriority = () =>
        activeRef.current && focusedRef.current;
      // A background card can draw in the DOM without allocating a new GPU context on every visit.
      // It keeps any context it already owns; selecting it can promote it again.
      entry.handlers.canUseGpu = () =>
        visibleRef.current && (!viewport || focusedRef.current);
      if (entry.value === null) {
        entry.value = mountTerminal(
          entry.host,
          terminalId,
          entry.handlers,
          viewport !== null,
        );
      } else {
        // Shown again: the terminal kept its screen, and only its settings may have changed meanwhile.
        entry.value.restyle(currentTerminalConfig());
      }
      const mounted = entry.value;
      mountedRef.current = mounted;
      slot.removeAttribute("aria-busy");
      mounted.webgl.setVisible(visibleRef.current);
      mounted.setShown(shownRef.current);
      mounted.syncSurface();
      mounted.setResizing(resizingRef.current);
      if (mounted.replayed) requestGpu(mounted);
      if (focusedRef.current) focusIfVisible();
    };
    const reveal = terminalReveal({
      isWarm: () => terminalHosts.has(terminalId),
      waitForFonts: terminalFontsReady,
      viewportSettled: viewport?.settled,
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
        handlers.canPrepare = () => true;
        handlers.hasInputPriority = () => false;
        handlers.canUseGpu = () => false;
        wakeTerminalFrames();
      }
      mountedRef.current = null;
    };
  }, [terminalId, viewport, requestGpu, focusIfVisible]);

  // Reprioritize pending work when the user pans or picks a different card.
  useLayoutEffect(() => {
    revealRef.current?.update(active && (inView || focused), focused);
  }, [active, inView, focused]);

  // A visible terminal can earn its GPU renderer when the user picks it.
  useEffect(() => {
    if (!inView) return;
    const mounted = mountedRef.current;
    if (mounted) requestGpu(mounted);
  }, [active, focused, inView, requestGpu]);

  useLayoutEffect(() => {
    resizingRef.current = resizeLive;
    mountedRef.current?.setResizing(resizeLive);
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
  // On SSH reconnect the same session ID gets a genuinely new output
  // channel, sequence space, and tmux redraw. Never reuse the ended xterm.
  terminalHosts.prune(
    new Set(
      state.sessions
        .filter((session) => !session.restorable)
        .map((session) => session.id),
    ),
  );
});
