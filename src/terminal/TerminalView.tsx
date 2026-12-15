import {
  memo,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
} from "react";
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
import { TerminalWriteQueue } from "@/terminal/terminal-write-queue";
import {
  queueTerminalFrame,
  wakeTerminalFrames,
} from "@/terminal/terminal-frame-queue";
import { TerminalViewport } from "@/terminal/terminal-viewport";
import { TerminalHosts, type Hosted } from "@/terminal/terminal-registry";
import {
  snapshotGeneration,
  terminalGenerations,
} from "@/terminal/terminal-generation";
import { terminalReveal } from "@/terminal/terminal-reveal";
import {
  canUseTerminalSurface,
  guardTerminalInput,
} from "@/terminal/terminal-input";
import {
  currentTerminalOwnershipSnapshot,
  keepHostedTerminals,
  useTerminalOwnership,
} from "@/terminal/terminal-window";
import { useWindowStore } from "@/windows/window-store";
import { WindowOwnerBadge } from "@/windows/WindowOwnerBadge";
import { useWorkspaceStore } from "@/workspace/workspace-store";

interface TerminalViewProps {
  terminalId: string;
  /** Only the visible terminal is fitted and focused. */
  active: boolean;
  /** Whether this terminal takes the keyboard when it is shown: of several open at once, only the picked one does. */
  focused?: boolean;
  /** Whether the terminal is on the team's screen now. Coming back asks for its GPU renderer again, so it counts as seen. */
  inView?: boolean;
  /** During a drag the terminal keeps its size and the card clips it; the size is fitted and sent once on release, because each resize reallocates the WebGL canvas and makes the agent redraw. */
  resizeLive?: boolean;
  onExit?: (exitCode: number | null) => void;
  className?: string;
}

interface Mounted {
  terminal: Terminal;
  /** Fits the screen to its box and tells the process the size, even when it did not change. */
  refit: () => void;
  /** During a drag the terminal keeps its size and the card clips it; on release the size is fitted and sent once, because each resize reallocates the WebGL canvas and makes the agent redraw. */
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
  let attachedGeneration: number | null = null;
  const isCurrentGeneration = () =>
    attachedGeneration === null ||
    terminalGenerations.current(terminalId) === attachedGeneration;
  const sendSize = createResizeSender((size) =>
    isCurrentGeneration()
      ? commands
          .resizeTerminal(terminalId, size.cols, size.rows)
          .then((result) => {
            sentToProcess ||= result.status === "ok";
            return result.status === "ok";
          })
      : Promise.resolve(false),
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
  const sendScreenSize = () => {
    sendSize({ cols: terminal.cols, rows: terminal.rows });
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
      fit.fit();
      sendScreenSize();
    }
  };

  const cancelFit = () => {
    pendingFit?.();
    pendingFit = null;
    forceFit = false;
  };

  const requestFit = (force = false) => {
    if (!shown || !sized || disposed) return;
    if (resizing) {
      cancelFit();
      return;
    }
    forceFit ||= force;
    if (pendingFit) return;
    pendingFit = queueTerminalFrame(
      () => {
        pendingFit = null;
        const force = forceFit;
        forceFit = false;
        fitIfVisible(force);
      },
      () =>
        handlers.hasInputPriority()
          ? "input"
          : firstFit
            ? "reveal"
            : "background",
      () => handlers.canPrepare(),
    );
  };

  let disposed = false;

  // Everything written to the terminal goes through this queue, in order: the replay, the live output, the exit line.
  const output = new TerminalWriteQueue(
    (data, done) => terminal.write(data, done),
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
      // A late attach reply from an older generation loses to the newer mount that already owns
      // the session in this window; its stream was replaced on the backend too.
      const generation = snapshotGeneration(snapshot);
      if (!terminalGenerations.accept(terminalId, generation)) {
        return;
      }
      attachedGeneration = generation;
      // Once subscribed, drain the snapshot and live stream in order, even if the camera moves again.
      // Waiting for idle here could buffer live output for as long as someone keeps panning.
      cancelAttach = queueTerminalFrame(() => {
        cancelAttach = null;
        if (disposed) return;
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
    // A late keystroke from an older mount generation must not reach the session's new owner.
    if (!isCurrentGeneration()) return;
    // A dead session rejects input; there is nothing useful to do about it.
    void commands.writeTerminal(terminalId, data);
    useTerminalStore.getState().woken(terminalId);
  });
  // An ancestor with display:none (the Remote view over the workspace) stops xterm painting, and
  // coming back at the same size fits nothing: repaint when the container gets a box again.
  let hadBox = true;
  const observer = new ResizeObserver(() => {
    const hasBox = container.clientWidth > 0 && container.clientHeight > 0;
    if (hasBox && !hadBox && sized) terminal.refresh(0, terminal.rows - 1);
    hadBox = hasBox;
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
      if (resizing) {
        cancelFit();
      } else {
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
      output.clear();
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
  const ownership = useTerminalOwnership(props.terminalId);
  const worktree = useTerminalStore(
    (state) =>
      state.sessions.find((s) => s.id === props.terminalId && s.restorable)
        ?.worktreePath,
  );
  // A hidden team card or a secondary window must not mount a terminal owned elsewhere.
  if (ownership.status === "pending") {
    return (
      <div
        aria-busy="true"
        className={cn("size-full bg-background", props.className)}
      />
    );
  }
  if (ownership.status === "other") {
    return (
      <div
        className={cn(
          "flex size-full items-center justify-center bg-background",
          props.className,
        )}
      >
        <WindowOwnerBadge owner={ownership.owner} />
      </div>
    );
  }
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

/**
 * A session that is gone from the list is gone for good, and a session that belongs to another
 * window must release its xterm here too, even when its view is hidden. On SSH reconnect the
 * same session ID gets a genuinely new output channel, sequence space and remote redraw, so the
 * old xterm is never reused. What remains is mounted fresh with the backend's replay.
 */
function pruneTerminalHosts() {
  const ownership = currentTerminalOwnershipSnapshot();
  const liveIds = ownership.sessions.filter((session) => !session.restorable);
  const live = liveIds.map((session) => session.id);
  terminalHosts.prune(keepHostedTerminals(ownership, live));
  terminalGenerations.retain(new Set(live));
}
useTerminalStore.subscribe(pruneTerminalHosts);
useWindowStore.subscribe(pruneTerminalHosts);
useWorkspaceStore.subscribe(pruneTerminalHosts);
