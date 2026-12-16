import {
  ArrowClockwiseIcon,
  ArrowLeftIcon,
  HouseIcon,
  SquaresFourIcon,
} from "@phosphor-icons/react";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ClipboardEvent as ReactClipboardEvent,
  type FocusEvent as ReactFocusEvent,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent as ReactPointerEvent,
  type WheelEvent as ReactWheelEvent,
} from "react";

import { TooltipIconButton } from "@/components/TooltipIconButton";
import {
  emulatorApi,
  type EmulatorFrame,
  type EmulatorKeyInput,
  type EmulatorSession,
  type EmulatorTouchPoint,
} from "@/emulator/emulator-api";
import { emulatorScreenRect } from "@/emulator/emulator-screen";
import { emulatorVisualSize } from "@/emulator/team-emulator";
import { useDocumentVisible } from "@/emulator/use-document-visible";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { emulatorCopy } from "@/ui-copy/emulator";

const text = emulatorCopy.emulator.node;
const WHEEL_SENSITIVITY = 1.5;
const WHEEL_MAX_DELTA = 0.5;
const WHEEL_STEP_EPSILON = 0.001;

function readDevicePixelRatio(): number {
  if (typeof window === "undefined") return 1;
  const ratio = window.devicePixelRatio;
  return Number.isFinite(ratio) && ratio > 0 ? ratio : 1;
}

interface DecodedFrame {
  width: number;
  height: number;
  bitmap: ImageBitmap;
}

export interface EmulatorSurfaceProps {
  session: EmulatorSession;
  active: boolean;
  visible: boolean;
  className?: string;
  onActivate?: () => void;
}

function bgraToRgba(frame: EmulatorFrame): Uint8ClampedArray<ArrayBuffer> {
  const bytes = new Uint8Array(frame.bytes);
  const rgba = new Uint8ClampedArray(
    new ArrayBuffer(frame.width * frame.height * 4),
  );
  for (let index = 0; index < rgba.length; index += 4) {
    rgba[index] = bytes[index + 2] ?? 0;
    rgba[index + 1] = bytes[index + 1] ?? 0;
    rgba[index + 2] = bytes[index] ?? 0;
    rgba[index + 3] = bytes[index + 3] ?? 255;
  }
  return rgba;
}

function clampUnit(value: number): number {
  return Math.min(1, Math.max(0, value));
}

function keyInputOf(event: ReactKeyboardEvent): EmulatorKeyInput | null {
  if (event.metaKey) return null;
  const shifted = event.shiftKey;
  const special = new Set([
    "Enter",
    "Backspace",
    "Tab",
    "Escape",
    "Delete",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "Home",
    "End",
    "PageUp",
    "PageDown",
  ]);
  if (special.has(event.key)) {
    return {
      key: event.key,
      code: event.code,
      shift: shifted,
      control: event.ctrlKey,
      alt: event.altKey,
    };
  }
  if (event.ctrlKey || event.altKey) {
    return {
      key: event.key,
      code: event.code,
      shift: shifted,
      control: event.ctrlKey,
      alt: event.altKey,
    };
  }
  return null;
}

/** The interactive Android screen: paints streamed frames, maps input to device coordinates and shows hardware keys. */
export function EmulatorSurface({
  session,
  active,
  visible,
  className,
  onActivate,
}: EmulatorSurfaceProps) {
  const rootRef = useRef<HTMLDivElement>(null);
  const containerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const screenRef = useRef<HTMLDivElement>(null);
  const decodedRef = useRef<DecodedFrame | null>(null);
  const frameSizeRef = useRef<{ width: number; height: number } | null>(null);
  const layoutKeyRef = useRef("");
  const pendingFrameRef = useRef<EmulatorFrame | null>(null);
  const decodingRef = useRef(false);
  const decodeTokenRef = useRef(0);
  const pumpDecodeRef = useRef<() => void>(() => undefined);
  const signaledAttemptRef = useRef("");
  const hadErrorRef = useRef(false);
  const activePointerRef = useRef<number | null>(null);
  const lastPointRef = useRef<{ x: number; y: number } | null>(null);
  const pendingMoveRef = useRef<{ x: number; y: number } | null>(null);
  const moveFrameRef = useRef<number | null>(null);
  const wheelPendingRef = useRef<{
    delta: number;
    point: { x: number; y: number };
  } | null>(null);
  const wheelFrameRef = useRef<number | null>(null);
  const wheelBusyRef = useRef(false);
  const pumpWheelRef = useRef<() => void>(() => undefined);
  const [streamKey, setStreamKey] = useState(0);
  const [frameState, setFrameState] = useState<{
    attempt: string;
    hasFrame: boolean;
    error: string | null;
  }>({ attempt: "", hasFrame: false, error: null });
  const documentVisible = useDocumentVisible();
  const displaySize = useMemo(() => emulatorVisualSize(session), [session]);
  const attemptIdentity = `${session.id}:${streamKey}`;
  const hasFrame =
    frameState.attempt === attemptIdentity && frameState.hasFrame;
  const streamError =
    frameState.attempt === attemptIdentity ? frameState.error : null;

  const reportStreamError = useCallback(
    (message: string) => {
      hadErrorRef.current = true;
      setFrameState((previous) => ({
        attempt: attemptIdentity,
        hasFrame:
          previous.attempt === attemptIdentity ? previous.hasFrame : false,
        error: message,
      }));
    },
    [attemptIdentity],
  );

  const paintLatest = useCallback(
    (force = false) => {
      const canvas = canvasRef.current;
      if (!canvas) return;
      const rect = canvas.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;
      const dpr = readDevicePixelRatio();
      const backingWidth = Math.max(1, Math.round(rect.width * dpr));
      const backingHeight = Math.max(1, Math.round(rect.height * dpr));
      const layoutKey = `${backingWidth}x${backingHeight}:${rect.width.toFixed(
        3,
      )}x${rect.height.toFixed(3)}:${dpr}`;
      const layoutChanged = layoutKeyRef.current !== layoutKey;
      if (!force && !layoutChanged) return;
      layoutKeyRef.current = layoutKey;
      if (canvas.width !== backingWidth) canvas.width = backingWidth;
      if (canvas.height !== backingHeight) canvas.height = backingHeight;
      const context = canvas.getContext("2d");
      if (!context) return;
      context.setTransform(1, 0, 0, 1, 0, 0);
      context.clearRect(0, 0, backingWidth, backingHeight);
      const decoded = decodedRef.current;
      if (!decoded) return;
      // Decoded frame dimensions already include the device orientation; use them over the rotation fallback.
      const frameSize = frameSizeRef.current ?? displaySize;
      const fit = emulatorScreenRect(
        backingWidth,
        backingHeight,
        frameSize.width,
        frameSize.height,
      );
      if (fit.width <= 0 || fit.height <= 0) return;
      const dx = Math.round(fit.x);
      const dy = Math.round(fit.y);
      const dw = Math.max(1, Math.round(fit.width));
      const dh = Math.max(1, Math.round(fit.height));
      context.imageSmoothingEnabled = true;
      context.imageSmoothingQuality = "high";
      context.drawImage(
        decoded.bitmap,
        0,
        0,
        decoded.width,
        decoded.height,
        dx,
        dy,
        dw,
        dh,
      );
    },
    [displaySize],
  );

  const drawRef = useRef(paintLatest);
  useEffect(() => {
    drawRef.current = paintLatest;
  }, [paintLatest]);

  useEffect(
    () => () => {
      decodeTokenRef.current += 1;
      pendingFrameRef.current = null;
      const previous = decodedRef.current;
      if (previous) previous.bitmap.close();
      decodedRef.current = null;
      if (moveFrameRef.current !== null) {
        cancelAnimationFrame(moveFrameRef.current);
        moveFrameRef.current = null;
      }
      if (wheelFrameRef.current !== null) {
        cancelAnimationFrame(wheelFrameRef.current);
        wheelFrameRef.current = null;
      }
      wheelPendingRef.current = null;
    },
    [],
  );

  // Keep the canvas buffer matched to the visual rect (ancestor zoom and DPR) and repaint after zoom changes.
  useEffect(() => {
    if (!visible) return;
    let frame = 0;
    let disposed = false;
    const tick = () => {
      if (disposed) return;
      drawRef.current(false);
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => {
      disposed = true;
      cancelAnimationFrame(frame);
    };
  }, [visible]);

  const pumpDecode = useCallback(() => {
    if (decodingRef.current) return;
    const frame = pendingFrameRef.current;
    if (!frame) return;
    pendingFrameRef.current = null;
    decodingRef.current = true;
    const token = decodeTokenRef.current;
    const attempt = attemptIdentity;
    const source =
      frame.format === "image"
        ? new Blob([frame.bytes], { type: frame.mimeType ?? "image/png" })
        : new ImageData(bgraToRgba(frame), frame.width, frame.height);
    const finish = () => {
      decodingRef.current = false;
      if (pendingFrameRef.current) pumpDecodeRef.current();
    };
    void createImageBitmap(source)
      .then((bitmap) => {
        if (token !== decodeTokenRef.current) {
          bitmap.close();
          finish();
          return;
        }
        const old = decodedRef.current;
        if (old) old.bitmap.close();
        decodedRef.current = {
          width: frame.width,
          height: frame.height,
          bitmap,
        };
        frameSizeRef.current = {
          width: frame.width,
          height: frame.height,
        };
        if (signaledAttemptRef.current !== attempt || hadErrorRef.current) {
          signaledAttemptRef.current = attempt;
          hadErrorRef.current = false;
          setFrameState({ attempt, hasFrame: true, error: null });
        }
        drawRef.current(true);
        finish();
      })
      .catch((error: unknown) => {
        if (token === decodeTokenRef.current) {
          reportStreamError(errorMessage(error));
        }
        finish();
      });
  }, [attemptIdentity, reportStreamError]);

  useEffect(() => {
    pumpDecodeRef.current = pumpDecode;
  }, [pumpDecode]);

  const applyFrame = useCallback((frame: EmulatorFrame) => {
    if (frame.width <= 0 || frame.height <= 0) return;
    pendingFrameRef.current = frame;
    pumpDecodeRef.current();
  }, []);

  const streaming = session.state === "connected" && visible && documentVisible;
  const streamingRef = useRef(streaming);
  useEffect(() => {
    streamingRef.current = streaming;
    if (streaming) return;
    activePointerRef.current = null;
    lastPointRef.current = null;
    pendingMoveRef.current = null;
    if (moveFrameRef.current !== null) {
      cancelAnimationFrame(moveFrameRef.current);
      moveFrameRef.current = null;
    }
    if (wheelFrameRef.current !== null) {
      cancelAnimationFrame(wheelFrameRef.current);
      wheelFrameRef.current = null;
    }
    wheelPendingRef.current = null;
  }, [streaming]);

  useEffect(() => {
    if (!streaming) return;
    let disposed = false;
    let stop: (() => void) | null = null;
    emulatorApi
      .startFrameStream(session.id, {
        onFrame: (frame) => {
          if (disposed) return;
          applyFrame(frame);
        },
        onError: (message) => {
          if (!disposed) reportStreamError(message);
        },
      })
      .then((cleanup) => {
        if (disposed) cleanup();
        else stop = cleanup;
      })
      .catch((error: unknown) => {
        if (!disposed) reportStreamError(errorMessage(error));
      });
    return () => {
      disposed = true;
      decodeTokenRef.current += 1;
      pendingFrameRef.current = null;
      stop?.();
    };
  }, [applyFrame, reportStreamError, session.id, streaming]);

  const screenPointOf = useCallback(
    (clientX: number, clientY: number): { x: number; y: number } | null => {
      const container = containerRef.current;
      if (!container) return null;
      const box = container.getBoundingClientRect();
      // Touch uses the displayed frame rect as-is; frames are already rotated, so no extra rotation here.
      const frameSize = frameSizeRef.current ?? displaySize;
      const rect = emulatorScreenRect(
        box.width,
        box.height,
        frameSize.width,
        frameSize.height,
      );
      if (rect.width <= 0 || rect.height <= 0) return null;
      return {
        x: clampUnit((clientX - box.left - rect.x) / rect.width),
        y: clampUnit((clientY - box.top - rect.y) / rect.height),
      };
    },
    [displaySize],
  );

  const sendPoints = useCallback(
    (points: readonly EmulatorTouchPoint[]): Promise<void> => {
      if (!streamingRef.current) return Promise.resolve();
      return emulatorApi.sendTouch(session.id, points).catch(() => {});
    },
    [session.id],
  );

  const flushMove = useCallback(() => {
    moveFrameRef.current = null;
    const point = pendingMoveRef.current;
    pendingMoveRef.current = null;
    if (!point || !streamingRef.current) return;
    void sendPoints([{ phase: "move", x: point.x, y: point.y }]);
  }, [sendPoints]);

  const releaseActivePointer = useCallback(
    (point?: { x: number; y: number } | null) => {
      if (activePointerRef.current === null) return;
      activePointerRef.current = null;
      if (moveFrameRef.current !== null) {
        cancelAnimationFrame(moveFrameRef.current);
        moveFrameRef.current = null;
      }
      pendingMoveRef.current = null;
      const last = point ?? lastPointRef.current ?? { x: 0, y: 0 };
      lastPointRef.current = null;
      if (streamingRef.current) {
        void sendPoints([{ phase: "end", x: last.x, y: last.y }]);
      }
    },
    [sendPoints],
  );

  const handlePointerDown = useCallback(
    (event: ReactPointerEvent<HTMLDivElement>) => {
      if (event.button !== 0 || !streaming) return;
      if (event.pointerType === "mouse" && event.button !== 0) return;
      onActivate?.();
      rootRef.current?.focus({ preventScroll: true });
      event.preventDefault();
      event.stopPropagation();
      const point = screenPointOf(event.clientX, event.clientY);
      if (!point) return;
      activePointerRef.current = event.pointerId;
      lastPointRef.current = point;
      void sendPoints([{ phase: "begin", x: point.x, y: point.y }]);
      try {
        event.currentTarget.setPointerCapture(event.pointerId);
      } catch {
        // Capture is optional.
      }
    },
    [onActivate, screenPointOf, sendPoints, streaming],
  );

  const handlePointerMove = useCallback(
    (event: ReactPointerEvent<HTMLDivElement>) => {
      if (activePointerRef.current !== event.pointerId) return;
      if (!streamingRef.current) {
        activePointerRef.current = null;
        pendingMoveRef.current = null;
        return;
      }
      event.preventDefault();
      const point = screenPointOf(event.clientX, event.clientY);
      if (!point) return;
      lastPointRef.current = point;
      pendingMoveRef.current = point;
      if (moveFrameRef.current === null) {
        moveFrameRef.current = requestAnimationFrame(flushMove);
      }
    },
    [flushMove, screenPointOf],
  );

  const finishPointer = useCallback(
    (event: ReactPointerEvent<HTMLDivElement>) => {
      if (activePointerRef.current !== event.pointerId) return;
      event.preventDefault();
      const point = screenPointOf(event.clientX, event.clientY) ??
        lastPointRef.current ?? { x: 0, y: 0 };
      releaseActivePointer(point);
    },
    [releaseActivePointer, screenPointOf],
  );

  const handlePointerUnexpected = useCallback(
    (event: ReactPointerEvent<HTMLDivElement>) => {
      if (activePointerRef.current !== event.pointerId) return;
      releaseActivePointer();
    },
    [releaseActivePointer],
  );

  const handleRootBlur = useCallback(
    (event: ReactFocusEvent<HTMLDivElement>) => {
      const next = event.relatedTarget;
      if (next instanceof Node && event.currentTarget.contains(next)) return;
      releaseActivePointer();
    },
    [releaseActivePointer],
  );

  useEffect(() => {
    const release = () => releaseActivePointer();
    const onVisibility = () => {
      if (
        typeof document !== "undefined" &&
        document.visibilityState === "hidden"
      ) {
        releaseActivePointer();
      }
    };
    window.addEventListener("blur", release);
    if (typeof document !== "undefined") {
      document.addEventListener("visibilitychange", onVisibility);
    }
    return () => {
      window.removeEventListener("blur", release);
      if (typeof document !== "undefined") {
        document.removeEventListener("visibilitychange", onVisibility);
      }
    };
  }, [releaseActivePointer]);

  const pumpWheel = useCallback(() => {
    wheelFrameRef.current = null;
    if (!streamingRef.current) {
      wheelPendingRef.current = null;
      return;
    }
    if (wheelBusyRef.current) return;
    const pending = wheelPendingRef.current;
    wheelPendingRef.current = null;
    if (!pending || Math.abs(pending.delta) < WHEEL_STEP_EPSILON) return;
    const endY = clampUnit(pending.point.y + pending.delta);
    wheelBusyRef.current = true;
    void sendPoints([
      { phase: "begin", x: pending.point.x, y: pending.point.y },
      { phase: "move", x: pending.point.x, y: endY },
      { phase: "end", x: pending.point.x, y: endY },
    ]).finally(() => {
      wheelBusyRef.current = false;
      if (streamingRef.current && wheelPendingRef.current) {
        if (wheelFrameRef.current === null) {
          wheelFrameRef.current = requestAnimationFrame(() =>
            pumpWheelRef.current(),
          );
        }
      }
    });
  }, [sendPoints]);

  useEffect(() => {
    pumpWheelRef.current = pumpWheel;
  }, [pumpWheel]);

  const handleWheel = useCallback(
    (event: ReactWheelEvent<HTMLDivElement>) => {
      if (!streaming) return;
      event.preventDefault();
      event.stopPropagation();
      const point = screenPointOf(event.clientX, event.clientY);
      if (!point) return;
      const container = containerRef.current;
      const box = container?.getBoundingClientRect();
      if (!box) return;
      const frameSize = frameSizeRef.current ?? displaySize;
      const screenRect = emulatorScreenRect(
        box.width,
        box.height,
        frameSize.width,
        frameSize.height,
      );
      const span = Math.max(screenRect.height, 1);
      const step = Math.max(
        -WHEEL_MAX_DELTA,
        Math.min(WHEEL_MAX_DELTA, (event.deltaY / span) * WHEEL_SENSITIVITY),
      );
      const previous = wheelPendingRef.current;
      const delta = Math.max(
        -WHEEL_MAX_DELTA,
        Math.min(WHEEL_MAX_DELTA, (previous?.delta ?? 0) + step),
      );
      wheelPendingRef.current = { delta, point };
      if (!wheelBusyRef.current && wheelFrameRef.current === null) {
        wheelFrameRef.current = requestAnimationFrame(() =>
          pumpWheelRef.current(),
        );
      }
    },
    [displaySize, screenPointOf, streaming],
  );

  const handleKeyDown = useCallback(
    (event: ReactKeyboardEvent<HTMLDivElement>) => {
      if (!streaming || !active) return;
      if (event.key === "Tab") return;
      if (event.metaKey) return;
      if (
        event.key.length === 1 &&
        !event.ctrlKey &&
        !event.altKey &&
        !event.metaKey
      ) {
        event.preventDefault();
        event.stopPropagation();
        void emulatorApi.typeText(session.id, event.key).catch(() => undefined);
        return;
      }
      const input = keyInputOf(event);
      if (!input) return;
      event.preventDefault();
      event.stopPropagation();
      void emulatorApi.sendKey(session.id, input).catch(() => undefined);
    },
    [active, session.id, streaming],
  );

  const handlePaste = useCallback(
    (event: ReactClipboardEvent<HTMLDivElement>) => {
      if (!streaming || !active) return;
      const value = event.clipboardData.getData("text");
      if (!value) return;
      event.preventDefault();
      event.stopPropagation();
      void emulatorApi.typeText(session.id, value).catch(() => undefined);
    },
    [active, session.id, streaming],
  );

  const pressButton = useCallback(
    (button: "home" | "back" | "recents") => {
      onActivate?.();
      if (!streaming) return;
      void emulatorApi.sendButton(session.id, button).catch(() => undefined);
    },
    [onActivate, session.id, streaming],
  );

  const rotate = useCallback(() => {
    onActivate?.();
    if (!streaming) return;
    const rotation = ((session.rotation + 90) % 360) as 0 | 90 | 180 | 270;
    void emulatorApi.rotateSession(session.id, rotation).catch(() => undefined);
  }, [onActivate, session.id, session.rotation, streaming]);

  const title = session.deviceName || text.untitled;

  return (
    <div
      ref={rootRef}
      data-emulator-surface={session.id}
      tabIndex={active ? 0 : -1}
      onKeyDown={handleKeyDown}
      onPaste={handlePaste}
      onBlur={handleRootBlur}
      onPointerDown={(event) => event.stopPropagation()}
      className={cn(
        "flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden outline-none",
        className,
      )}
    >
      <div
        ref={containerRef}
        className="relative min-h-0 flex-1 overflow-hidden bg-muted/20"
        onPointerDown={(event) => event.stopPropagation()}
        onWheel={(event) => event.stopPropagation()}
      >
        <canvas
          ref={canvasRef}
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 size-full"
        />
        <div
          ref={screenRef}
          role="application"
          aria-label={text.screenLabel(title)}
          className={cn(
            "absolute inset-0 touch-none outline-none",
            streaming ? "cursor-default" : "cursor-not-allowed",
          )}
          onPointerDown={handlePointerDown}
          onPointerMove={handlePointerMove}
          onPointerUp={finishPointer}
          onPointerCancel={handlePointerUnexpected}
          onLostPointerCapture={handlePointerUnexpected}
          onWheel={handleWheel}
        />
        {streamError !== null ? (
          <div
            role="status"
            className="absolute inset-x-3 top-1/2 -translate-y-1/2 rounded-md border border-destructive/40 bg-card/95 p-2 text-center text-meta text-destructive shadow-sm"
          >
            <p>{text.messages.streamError}</p>
            <p className="mt-0.5 wrap-anywhere text-muted-foreground">
              {streamError}
            </p>
            <button
              type="button"
              className="mt-2 rounded-md border border-hairline bg-sidebar px-2 py-1 text-meta text-foreground hover:bg-sidebar-accent"
              onClick={() => {
                setStreamKey((key) => key + 1);
              }}
            >
              {text.messages.streamRetry}
            </button>
          </div>
        ) : !hasFrame ? (
          <p
            role="status"
            className="pointer-events-none absolute inset-x-3 top-1/2 -translate-y-1/2 text-center text-meta text-muted-foreground"
          >
            {text.messages.waitingFrame}
          </p>
        ) : null}
      </div>
      <div
        role="toolbar"
        aria-label={text.controls}
        className="flex h-8 shrink-0 items-center justify-center gap-0.5 border-t border-hairline bg-sidebar px-1"
        onPointerDown={(event) => event.stopPropagation()}
      >
        <TooltipIconButton
          label={text.back}
          aria-label={text.back}
          className="size-6"
          disabled={!streaming}
          onClick={() => pressButton("back")}
        >
          <ArrowLeftIcon />
        </TooltipIconButton>
        <TooltipIconButton
          label={text.home}
          aria-label={text.home}
          className="size-6"
          disabled={!streaming}
          onClick={() => pressButton("home")}
        >
          <HouseIcon />
        </TooltipIconButton>
        <TooltipIconButton
          label={text.recents}
          aria-label={text.recents}
          className="size-6"
          disabled={!streaming}
          onClick={() => pressButton("recents")}
        >
          <SquaresFourIcon />
        </TooltipIconButton>
        <TooltipIconButton
          label={text.rotate}
          aria-label={text.rotate}
          className="size-6"
          disabled={!streaming}
          onClick={rotate}
        >
          <ArrowClockwiseIcon />
        </TooltipIconButton>
      </div>
    </div>
  );
}
