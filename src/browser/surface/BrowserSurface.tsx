import { useCallback, useEffect, useRef } from "react";

import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";

import { SurfaceRuntime, type SurfaceEnvironment } from "./surface-runtime";
import {
  mouseButtonOf,
  surfaceEditCommand,
  surfaceModifiers,
  surfacePoint,
  surfaceWheelDelta,
} from "./surface-input";
import {
  limitSurfaceSize,
  normalizeDisplayScale,
  SURFACE_SCALE_DEBOUNCE_MS,
  visualSurfaceScale,
} from "./surface-resolution";
import type {
  SurfaceInput,
  SurfaceMouseButton,
  SurfaceSize,
} from "./surface-types";

export interface BrowserSurfaceProps {
  page: number;
  active: boolean;
  visible: boolean;
  viewport?: { width: number; height: number };
  className?: string;
  /** Called on the first pointer press of an inactive but visible surface. */
  onActivate?: () => void;
}

interface LatestProps {
  page: number;
  active: boolean;
  visible: boolean;
  viewport: SurfaceSize | null;
}

interface PressedKey {
  key: string;
  code: string;
  modifiers: number;
  page: number;
}

interface ActivePointer {
  pointerId: number;
  button: SurfaceMouseButton;
  page: number;
  x: number;
  y: number;
  modifiers: number;
}

/** A reusable page surface: paints engine frames on a canvas and forwards input for one page. */
export function BrowserSurface({
  page,
  active,
  visible,
  viewport,
  className,
  onActivate,
}: BrowserSurfaceProps) {
  const rootRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const runtimeRef = useRef<SurfaceRuntime | null>(null);
  const releaseInputRef = useRef<(() => void) | null>(null);
  const scaleSchedulerRef = useRef<(() => void) | null>(null);
  const onActivateRef = useRef(onActivate);
  const viewportWidth = viewport?.width ?? null;
  const viewportHeight = viewport?.height ?? null;
  const initialViewport = createViewport(viewportWidth, viewportHeight);
  const propsRef = useRef<LatestProps>({
    page,
    active,
    visible,
    viewport: initialViewport,
  });
  const envRef = useRef<SurfaceEnvironment>({
    page,
    active,
    visible,
    viewport: initialViewport,
    layout: { width: 0, height: 0 },
    displayScale: 1,
    inViewport: true,
    documentVisible:
      typeof document === "undefined"
        ? true
        : document.visibilityState !== "hidden",
  });
  const restoreFocusRef = useRef(false);
  const deactivatingRef = useRef(false);

  const syncFocus = useCallback(() => {
    const runtime = runtimeRef.current;
    if (!runtime) return;
    const input = inputRef.current;
    const latest = propsRef.current;
    const focused =
      Boolean(input && document.activeElement === input) &&
      latest.active &&
      latest.visible &&
      Number.isSafeInteger(latest.page) &&
      latest.page >= 0;
    runtime.sendFocus(focused);
  }, []);

  const fitCanvas = useCallback(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const fixed = propsRef.current.viewport;
    if (!fixed) {
      canvas.style.width = "";
      canvas.style.height = "";
      return;
    }
    const { width, height } = envRef.current.layout;
    if (width <= 0 || height <= 0) return;
    const scale = Math.min(width / fixed.width, height / fixed.height);
    if (!Number.isFinite(scale) || scale <= 0) return;
    canvas.style.width = `${fixed.width * scale}px`;
    canvas.style.height = `${fixed.height * scale}px`;
  }, []);

  useEffect(() => {
    onActivateRef.current = onActivate;
  }, [onActivate]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const runtime = new SurfaceRuntime(envRef.current.page, canvas);
    runtimeRef.current = runtime;
    runtime.update(envRef.current);
    syncFocus();
    return () => {
      releaseInputRef.current?.();
      runtimeRef.current = null;
      runtime.dispose();
    };
  }, [syncFocus]);

  useEffect(() => {
    const oldPage = propsRef.current.page;
    if (oldPage !== page || !active || !visible) {
      releaseInputRef.current?.();
    }
    const nextViewport = createViewport(viewportWidth, viewportHeight);
    propsRef.current = { page, active, visible, viewport: nextViewport };
    envRef.current = {
      ...envRef.current,
      page,
      active,
      visible,
      viewport: nextViewport,
    };
    fitCanvas();
    runtimeRef.current?.update({
      page,
      active,
      visible,
      viewport: nextViewport,
    });
    scaleSchedulerRef.current?.();
    const input = inputRef.current;
    if (input && (!active || !visible) && document.activeElement === input) {
      restoreFocusRef.current = true;
      deactivatingRef.current = true;
      input.blur();
      deactivatingRef.current = false;
    } else if (input && active && visible && restoreFocusRef.current) {
      restoreFocusRef.current = false;
      const activeElement = document.activeElement;
      if (!activeElement || activeElement === document.body) {
        input.focus({ preventScroll: true });
      }
    }
    syncFocus();
  }, [
    page,
    active,
    visible,
    viewportWidth,
    viewportHeight,
    syncFocus,
    fitCanvas,
  ]);

  useEffect(() => {
    const root = rootRef.current;
    const canvas = canvasRef.current;
    if (!root || !canvas) return;

    const applyLayout = (width: number, height: number) => {
      const current = envRef.current.layout;
      if (current.width === width && current.height === height) return;
      const layout = { width, height };
      envRef.current = { ...envRef.current, layout };
      fitCanvas();
      runtimeRef.current?.update({ layout });
      scaleSchedulerRef.current?.();
    };
    const readLayout = () => {
      applyLayout(root.clientWidth, root.clientHeight);
    };
    readLayout();

    let resizeObserver: ResizeObserver | null = null;
    if (typeof ResizeObserver !== "undefined") {
      resizeObserver = new ResizeObserver((entries) => {
        const entry = entries[entries.length - 1];
        if (!entry) return;
        const box = entry.contentRect;
        applyLayout(
          box.width > 0 ? box.width : root.clientWidth,
          box.height > 0 ? box.height : root.clientHeight,
        );
      });
      resizeObserver.observe(root);
    }
    window.addEventListener("resize", readLayout);

    const updateInViewport = (inViewport: boolean) => {
      if (envRef.current.inViewport === inViewport) return;
      if (!inViewport) releaseInputRef.current?.();
      envRef.current = { ...envRef.current, inViewport };
      runtimeRef.current?.update({ inViewport });
    };
    let intersectionObserver: IntersectionObserver | null = null;
    if (typeof IntersectionObserver !== "undefined") {
      intersectionObserver = new IntersectionObserver(
        (entries) => {
          const entry = entries[entries.length - 1];
          if (!entry) return;
          updateInViewport(entry.isIntersecting);
        },
        { threshold: 0 },
      );
      intersectionObserver.observe(root);
    }

    const updateDocumentVisible = () => {
      const documentVisible = document.visibilityState === "visible";
      if (envRef.current.documentVisible === documentVisible) return;
      if (!documentVisible) releaseInputRef.current?.();
      envRef.current = { ...envRef.current, documentVisible };
      runtimeRef.current?.update({ documentVisible });
    };
    document.addEventListener("visibilitychange", updateDocumentVisible);
    window.addEventListener("focus", updateDocumentVisible);
    window.addEventListener("blur", updateDocumentVisible);
    window.addEventListener("resize", updateDocumentVisible);
    updateDocumentVisible();

    return () => {
      resizeObserver?.disconnect();
      intersectionObserver?.disconnect();
      window.removeEventListener("resize", readLayout);
      document.removeEventListener("visibilitychange", updateDocumentVisible);
      window.removeEventListener("focus", updateDocumentVisible);
      window.removeEventListener("blur", updateDocumentVisible);
      window.removeEventListener("resize", updateDocumentVisible);
    };
  }, [fitCanvas]);

  useEffect(() => {
    const root = rootRef.current;
    const canvas = canvasRef.current;
    if (!root || !canvas) return;

    let timer: ReturnType<typeof setTimeout> | null = null;
    let lastMeasured: number | null = null;
    let disposed = false;

    const measure = () => {
      if (disposed) return;
      const view = limitSurfaceSize(
        propsRef.current.viewport ?? envRef.current.layout,
      );
      if (view.width <= 0 || view.height <= 0) return;
      const rect = canvas.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;
      const scale = visualSurfaceScale(
        rect.width,
        rect.height,
        view.width,
        view.height,
        readDevicePixelRatio(),
      );
      const measured = Math.round(scale * 1000) / 1000;
      if (
        lastMeasured !== null &&
        Math.abs(measured - lastMeasured) <= 0.0005
      ) {
        return;
      }
      lastMeasured = measured;
      const displayScale = normalizeDisplayScale(measured);
      if (envRef.current.displayScale === displayScale) return;
      envRef.current = { ...envRef.current, displayScale };
      runtimeRef.current?.update({ displayScale });
    };

    const schedule = () => {
      if (disposed) return;
      if (timer !== null) clearTimeout(timer);
      timer = setTimeout(() => {
        timer = null;
        measure();
      }, SURFACE_SCALE_DEBOUNCE_MS);
    };

    scaleSchedulerRef.current = schedule;
    measure();

    let mutationObserver: MutationObserver | null = null;
    if (typeof MutationObserver !== "undefined") {
      mutationObserver = new MutationObserver(schedule);
      for (
        let element: Element | null = root.parentElement;
        element;
        element = element.parentElement
      ) {
        mutationObserver.observe(element, {
          attributes: true,
          attributeFilter: ["style", "class"],
        });
      }
    }

    let dprQuery: MediaQueryList | null = null;
    const onDprChange = () => {
      armDpr();
      schedule();
    };
    const armDpr = () => {
      dprQuery?.removeEventListener("change", onDprChange);
      if (typeof window.matchMedia !== "function") return;
      dprQuery = window.matchMedia(
        `(resolution: ${readDevicePixelRatio()}dppx)`,
      );
      dprQuery.addEventListener("change", onDprChange);
    };
    armDpr();

    const onWindowResize = () => schedule();
    window.addEventListener("resize", onWindowResize);
    window.addEventListener("orientationchange", onWindowResize);
    const visualViewport = window.visualViewport;
    visualViewport?.addEventListener("resize", onWindowResize);
    document.addEventListener("visibilitychange", onWindowResize);

    return () => {
      disposed = true;
      if (timer !== null) clearTimeout(timer);
      if (scaleSchedulerRef.current === schedule) {
        scaleSchedulerRef.current = null;
      }
      mutationObserver?.disconnect();
      dprQuery?.removeEventListener("change", onDprChange);
      window.removeEventListener("resize", onWindowResize);
      window.removeEventListener("orientationchange", onWindowResize);
      visualViewport?.removeEventListener("resize", onWindowResize);
      document.removeEventListener("visibilitychange", onWindowResize);
    };
  }, []);

  useEffect(() => {
    const canvas = canvasRef.current;
    const root = rootRef.current;
    const input = inputRef.current;
    if (!canvas || !root || !input) return;

    const acceptsInput = () => {
      const latest = propsRef.current;
      return (
        latest.active &&
        latest.visible &&
        Number.isSafeInteger(latest.page) &&
        latest.page >= 0
      );
    };
    const dispatch = (inputEvent: SurfaceInput) => {
      runtimeRef.current?.sendInput(inputEvent);
    };
    const dispatchTo = (targetPage: number, inputEvent: SurfaceInput) => {
      runtimeRef.current?.sendInputTo(targetPage, inputEvent);
    };
    const viewSize = (): SurfaceSize =>
      limitSurfaceSize(propsRef.current.viewport ?? envRef.current.layout);
    const pointOf = (event: { clientX: number; clientY: number }) =>
      surfacePoint(canvas, viewSize(), event.clientX, event.clientY);

    let activePointer: ActivePointer | null = null;
    const clickState: {
      time: number;
      button: SurfaceMouseButton | null;
      pointerId: number;
      x: number;
      y: number;
      count: number;
    } = { time: 0, button: null, pointerId: -1, x: 0, y: 0, count: 0 };

    const clickCount = (
      button: SurfaceMouseButton,
      pointerId: number,
      x: number,
      y: number,
    ): number => {
      const now = performance.now();
      if (
        clickState.button === button &&
        clickState.pointerId === pointerId &&
        now - clickState.time < 500 &&
        Math.hypot(x - clickState.x, y - clickState.y) <= 4
      ) {
        clickState.count = Math.min(3, clickState.count + 1);
      } else {
        clickState.count = 1;
        clickState.button = button;
        clickState.pointerId = pointerId;
      }
      clickState.time = now;
      clickState.x = x;
      clickState.y = y;
      return clickState.count;
    };

    const pressedKeys = new Map<string, PressedKey>();
    let composing = false;
    let compositionPage: number | null = null;
    let compositionCancelled = false;
    let ignoreInput = false;
    let ignoreInputTimer = 0;

    const releasePointerCapture = (pointerId: number) => {
      try {
        if (canvas.hasPointerCapture(pointerId)) {
          canvas.releasePointerCapture(pointerId);
        }
      } catch {
        // Already released.
      }
    };

    const releasePressedKeys = () => {
      for (const pressed of pressedKeys.values()) {
        dispatchTo(pressed.page, {
          kind: "key",
          key: pressed.key,
          code: pressed.code,
          pressed: false,
          modifiers: pressed.modifiers,
          repeat: false,
        });
      }
      pressedKeys.clear();
    };

    const releaseActivePointer = () => {
      const pointer = activePointer;
      activePointer = null;
      if (!pointer) return;
      releasePointerCapture(pointer.pointerId);
      dispatchTo(pointer.page, {
        kind: "mouseButton",
        x: pointer.x,
        y: pointer.y,
        modifiers: pointer.modifiers,
        button: pointer.button,
        pressed: false,
        clicks: 1,
      });
    };

    const resetClickState = () => {
      clickState.time = 0;
      clickState.button = null;
      clickState.pointerId = -1;
      clickState.x = 0;
      clickState.y = 0;
      clickState.count = 0;
    };

    const cancelPendingComposition = (blockNextInput: boolean) => {
      const hadComposition = composing || compositionPage !== null;
      window.clearTimeout(ignoreInputTimer);
      if (hadComposition) {
        compositionCancelled = true;
        composing = false;
        compositionPage = null;
        ignoreInput = blockNextInput;
        if (blockNextInput) {
          ignoreInputTimer = window.setTimeout(() => {
            ignoreInput = false;
          }, 0);
        }
      } else {
        ignoreInput = false;
      }
      input.value = "";
    };

    const releasePendingInput = () => {
      cancelPendingComposition(true);
      releasePressedKeys();
      releaseActivePointer();
      resetClickState();
    };

    const handlePointerDown = (event: PointerEvent) => {
      const latest = propsRef.current;
      const validPage = Number.isSafeInteger(latest.page) && latest.page >= 0;
      if (!latest.visible || !validPage || activePointer !== null) return;
      const activating = !latest.active;
      event.preventDefault();
      event.stopPropagation();
      if (activating) onActivateRef.current?.();
      const button = mouseButtonOf(event.button);
      if (!button) return;
      input.focus({ preventScroll: true });
      if (activating) runtimeRef.current?.sendFocus(true);
      const point = pointOf(event);
      const clicks = clickCount(button, event.pointerId, point.x, point.y);
      const modifiers = surfaceModifiers(event);
      activePointer = {
        pointerId: event.pointerId,
        button,
        page: latest.page,
        x: point.x,
        y: point.y,
        modifiers,
      };
      try {
        canvas.setPointerCapture(event.pointerId);
      } catch {
        // Synthetic pointers cannot always be captured; moving still works.
      }
      dispatchTo(latest.page, {
        kind: "mouseButton",
        x: point.x,
        y: point.y,
        modifiers,
        button,
        pressed: true,
        clicks,
      });
    };

    const handlePointerMove = (event: PointerEvent) => {
      const pointer = activePointer;
      if (pointer !== null) {
        if (event.pointerId !== pointer.pointerId) return;
      } else if (!acceptsInput()) {
        return;
      }
      event.stopPropagation();
      const point = pointOf(event);
      const modifiers = surfaceModifiers(event);
      if (pointer !== null) {
        pointer.x = point.x;
        pointer.y = point.y;
        pointer.modifiers = modifiers;
      }
      dispatchTo(pointer?.page ?? propsRef.current.page, {
        kind: "mouseMove",
        x: point.x,
        y: point.y,
        modifiers,
        leave: false,
      });
    };

    const releasePointer = (event: PointerEvent, cancelled: boolean) => {
      const pointer = activePointer;
      if (!pointer || event.pointerId !== pointer.pointerId) return;
      activePointer = null;
      releasePointerCapture(pointer.pointerId);
      if (pointer.page === propsRef.current.page) {
        event.preventDefault();
        event.stopPropagation();
      }
      const point = cancelled ? { x: pointer.x, y: pointer.y } : pointOf(event);
      const modifiers = cancelled ? pointer.modifiers : surfaceModifiers(event);
      dispatchTo(pointer.page, {
        kind: "mouseButton",
        x: point.x,
        y: point.y,
        modifiers,
        button: pointer.button,
        pressed: false,
        clicks: 1,
      });
    };

    const handlePointerUp = (event: PointerEvent) => {
      releasePointer(event, false);
    };
    const handlePointerCancel = (event: PointerEvent) => {
      releasePointer(event, true);
    };
    const handlePointerLeave = (event: PointerEvent) => {
      if (!acceptsInput() || activePointer !== null) return;
      event.stopPropagation();
      const point = pointOf(event);
      dispatch({
        kind: "mouseMove",
        x: point.x,
        y: point.y,
        modifiers: surfaceModifiers(event),
        leave: true,
      });
    };

    const handleWheel = (event: WheelEvent) => {
      if (!acceptsInput()) return;
      event.preventDefault();
      event.stopPropagation();
      const point = pointOf(event);
      const view = viewSize();
      const viewHeight = view.height > 0 ? view.height : canvas.clientHeight;
      const delta = surfaceWheelDelta(event, viewHeight);
      if (delta.deltaX === 0 && delta.deltaY === 0) return;
      dispatch({
        kind: "wheel",
        x: point.x,
        y: point.y,
        modifiers: surfaceModifiers(event),
        deltaX: delta.deltaX,
        deltaY: delta.deltaY,
      });
    };

    const handleContextMenu = (event: MouseEvent) => {
      if (!acceptsInput()) return;
      event.preventDefault();
      event.stopPropagation();
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (!acceptsInput() || event.target !== input) return;
      if (event.isComposing || composing || event.keyCode === 229) return;
      const modifiers = surfaceModifiers(event);
      const edit = surfaceEditCommand(event);
      if (edit !== null) {
        event.preventDefault();
        event.stopPropagation();
        dispatch({ kind: "edit", command: edit });
        return;
      }
      const identity = event.code || event.key;
      pressedKeys.set(identity, {
        key: event.key,
        code: event.code,
        modifiers,
        page: propsRef.current.page,
      });
      dispatch({
        kind: "key",
        key: event.key,
        code: event.code,
        pressed: true,
        modifiers,
        repeat: event.repeat,
      });
      if (
        !event.ctrlKey &&
        !event.metaKey &&
        !event.altKey &&
        event.key.length === 1
      ) {
        dispatch({ kind: "text", text: event.key });
      }
      event.preventDefault();
      event.stopPropagation();
    };

    const handleKeyUp = (event: KeyboardEvent) => {
      if (!acceptsInput() || event.target !== input) return;
      if (event.isComposing || composing) return;
      const identity = event.code || event.key;
      const pressed = pressedKeys.get(identity);
      event.preventDefault();
      event.stopPropagation();
      if (!pressed) return;
      pressedKeys.delete(identity);
      dispatchTo(pressed.page, {
        kind: "key",
        key: pressed.key,
        code: pressed.code,
        pressed: false,
        modifiers: surfaceModifiers(event),
        repeat: false,
      });
    };

    const handleFocus = () => {
      syncFocus();
    };

    const handleBlur = () => {
      if (!deactivatingRef.current) restoreFocusRef.current = false;
      if (composing || compositionPage !== null) {
        compositionCancelled = true;
        composing = false;
        compositionPage = null;
      }
      ignoreInput = false;
      window.clearTimeout(ignoreInputTimer);
      input.value = "";
      releasePressedKeys();
      releaseActivePointer();
      resetClickState();
      runtimeRef.current?.sendFocus(false);
      queueMicrotask(syncFocus);
    };

    const handleCompositionStart = () => {
      composing = true;
      compositionPage = propsRef.current.page;
      compositionCancelled = false;
    };

    const handleCompositionEnd = (event: CompositionEvent) => {
      const cancelled = compositionCancelled;
      const page = compositionPage ?? propsRef.current.page;
      compositionCancelled = false;
      composing = false;
      compositionPage = null;
      const text = event.data || input.value;
      input.value = "";
      ignoreInput = true;
      window.clearTimeout(ignoreInputTimer);
      ignoreInputTimer = window.setTimeout(() => {
        ignoreInput = false;
      }, 0);
      if (cancelled || text.length === 0) return;
      if (!acceptsInput() || page !== propsRef.current.page) return;
      dispatchTo(page, { kind: "text", text });
    };

    const handleInput = (event: Event) => {
      if (!acceptsInput()) {
        input.value = "";
        return;
      }
      if (composing || (event as InputEvent).isComposing) return;
      if (ignoreInput) {
        ignoreInput = false;
        input.value = "";
        return;
      }
      const text = input.value;
      if (text.length > 0) {
        input.value = "";
        dispatch({ kind: "text", text });
      }
    };

    const handlePaste = (event: ClipboardEvent) => {
      if (!acceptsInput()) return;
      event.preventDefault();
      event.stopPropagation();
      dispatch({ kind: "edit", command: "paste" });
    };
    const handleCopy = (event: ClipboardEvent) => {
      if (!acceptsInput()) return;
      event.preventDefault();
      event.stopPropagation();
      dispatch({ kind: "edit", command: "copy" });
    };
    const handleCut = (event: ClipboardEvent) => {
      if (!acceptsInput()) return;
      event.preventDefault();
      event.stopPropagation();
      dispatch({ kind: "edit", command: "cut" });
    };

    releaseInputRef.current = releasePendingInput;
    canvas.addEventListener("pointerdown", handlePointerDown);
    canvas.addEventListener("pointermove", handlePointerMove);
    canvas.addEventListener("pointerup", handlePointerUp);
    canvas.addEventListener("pointercancel", handlePointerCancel);
    canvas.addEventListener("pointerleave", handlePointerLeave);
    canvas.addEventListener("wheel", handleWheel, { passive: false });
    canvas.addEventListener("contextmenu", handleContextMenu);
    root.addEventListener("keydown", handleKeyDown);
    root.addEventListener("keyup", handleKeyUp);
    input.addEventListener("focus", handleFocus);
    input.addEventListener("blur", handleBlur);
    input.addEventListener("compositionstart", handleCompositionStart);
    input.addEventListener("compositionend", handleCompositionEnd);
    input.addEventListener("input", handleInput);
    input.addEventListener("paste", handlePaste);
    input.addEventListener("copy", handleCopy);
    input.addEventListener("cut", handleCut);

    return () => {
      window.clearTimeout(ignoreInputTimer);
      releasePendingInput();
      releaseInputRef.current = null;
      canvas.removeEventListener("pointerdown", handlePointerDown);
      canvas.removeEventListener("pointermove", handlePointerMove);
      canvas.removeEventListener("pointerup", handlePointerUp);
      canvas.removeEventListener("pointercancel", handlePointerCancel);
      canvas.removeEventListener("pointerleave", handlePointerLeave);
      canvas.removeEventListener("wheel", handleWheel);
      canvas.removeEventListener("contextmenu", handleContextMenu);
      root.removeEventListener("keydown", handleKeyDown);
      root.removeEventListener("keyup", handleKeyUp);
      input.removeEventListener("focus", handleFocus);
      input.removeEventListener("blur", handleBlur);
      input.removeEventListener("compositionstart", handleCompositionStart);
      input.removeEventListener("compositionend", handleCompositionEnd);
      input.removeEventListener("input", handleInput);
      input.removeEventListener("paste", handlePaste);
      input.removeEventListener("copy", handleCopy);
      input.removeEventListener("cut", handleCut);
    };
  }, [syncFocus]);

  return (
    <div
      ref={rootRef}
      className={cn(
        "relative flex size-full touch-none items-center justify-center overflow-hidden bg-background select-none",
        className,
      )}
    >
      <canvas
        ref={canvasRef}
        aria-hidden="true"
        className="block size-full shrink-0"
      />
      <textarea
        ref={inputRef}
        aria-label={copy.browser.label}
        tabIndex={-1}
        rows={1}
        wrap="off"
        autoComplete="off"
        autoCorrect="off"
        autoCapitalize="off"
        spellCheck={false}
        className="pointer-events-none absolute top-0 left-0 size-px resize-none border-0 bg-transparent p-0 opacity-0 outline-none"
      />
    </div>
  );
}

function createViewport(
  width: number | null,
  height: number | null,
): SurfaceSize | null {
  if (
    width === null ||
    height === null ||
    !Number.isFinite(width) ||
    !Number.isFinite(height) ||
    width <= 0 ||
    height <= 0
  ) {
    return null;
  }
  return limitSurfaceSize({ width, height });
}

function readDevicePixelRatio(): number {
  if (typeof window === "undefined") return 1;
  const ratio = window.devicePixelRatio;
  return Number.isFinite(ratio) && ratio > 0 ? ratio : 1;
}
