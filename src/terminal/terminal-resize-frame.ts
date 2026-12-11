import type { Terminal } from "@xterm/xterm";

const HANDOFF_MS = 160;
const RENDER_TIMEOUT_MS = 500;

/** Keeps a copy of the rendered viewport over WebGL while its backing canvas is resized. */
export function holdTerminalResizeFrame(
  terminal: Terminal,
  onReady: () => void,
  onDisposed: () => void,
  canCopyPaint: () => boolean,
) {
  const screen = terminal.element?.querySelector(".xterm-screen");
  const surface = screen?.querySelector<HTMLCanvasElement>(
    ":scope > canvas:last-of-type",
  );
  if (!screen || !surface) return;

  const frame = document.createElement("canvas");
  const context = frame.getContext("2d");
  if (!context) return;
  frame.dataset.terminalResizeFrame = "";
  frame.setAttribute("aria-hidden", "true");
  frame.style.pointerEvents = "none";
  frame.style.zIndex = "1";

  let ready = false;
  let waitingForFinalPaint = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const dispose = () => {
    clearTimeout(timer);
    paint.dispose();
    frame.remove();
    onDisposed();
  };
  const paint = terminal.onRender(() => {
    if (!surface.isConnected) {
      dispose();
      return;
    }
    if (!surface.width || !surface.height || !canCopyPaint()) return;

    if (frame.width !== surface.width) frame.width = surface.width;
    if (frame.height !== surface.height) frame.height = surface.height;
    frame.style.width = surface.style.width;
    frame.style.height = surface.style.height;
    // The WebGL drawing buffer is still readable inside xterm's render event.
    context.globalCompositeOperation = "copy";
    context.drawImage(surface, 0, 0);

    if (!ready) {
      screen.append(frame);
      ready = true;
      onReady();
    }
    if (waitingForFinalPaint) {
      waitingForFinalPaint = false;
      clearTimeout(timer);
      // WebKit can present the WebGL surface after the xterm render callback.
      timer = setTimeout(dispose, HANDOFF_MS);
    }
  });
  terminal.refresh(0, terminal.rows - 1);

  return {
    get ready() {
      return ready;
    },
    resume() {
      clearTimeout(timer);
      waitingForFinalPaint = false;
    },
    finish() {
      clearTimeout(timer);
      waitingForFinalPaint = true;
      timer = setTimeout(dispose, RENDER_TIMEOUT_MS);
      terminal.refresh(0, terminal.rows - 1);
    },
    dispose,
  };
}
