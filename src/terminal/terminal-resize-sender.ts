export interface TerminalSize {
  cols: number;
  rows: number;
}

/** A terminal's size sender: call it with each size. */
export interface ResizeSender {
  (size: TerminalSize): void;
  /** The next size is sent even when the process has it, as when a session is attached. */
  forget(): void;
}

function sameSize(a: TerminalSize | null, b: TerminalSize): boolean {
  return a !== null && a.cols === b.cols && a.rows === b.rows;
}

/**
 * Sends a terminal's size to its process one request at a time, and only the latest size while
 * one is in flight. Backend commands run in parallel, so two quick resizes could land out of
 * order and leave the process with a size the screen no longer has.
 */
export function createResizeSender(
  send: (size: TerminalSize) => Promise<boolean>,
): ResizeSender {
  let sending = false;
  let latest: TerminalSize | null = null;
  // The size the process has accepted: a size it already has is not sent again. A size changed back while held is one it has.
  let accepted: TerminalSize | null = null;

  async function drain() {
    sending = true;
    while (latest) {
      const size = latest;
      latest = null;
      if (sameSize(accepted, size)) continue;
      let ok = false;
      try {
        ok = await send(size);
      } catch {
        // The session may be gone already; a newer size, if any, still goes out.
      }
      // A refused size is not the process's: the next request for it goes out again.
      if (ok) accepted = size;
    }
    sending = false;
  }

  const resize = ((size: TerminalSize) => {
    // A collapsed (0x0) surface has no size to give the process.
    if (size.cols <= 0 || size.rows <= 0) return;
    latest = size;
    if (!sending) void drain();
  }) as ResizeSender;
  resize.forget = () => {
    accepted = null;
  };
  return resize;
}
