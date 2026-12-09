import { queueTerminalFrame } from "@/terminal/terminal-frame-queue";

/** An expanded card can exist without a terminal view. The live session is not owned by this ticket. */
export function terminalReveal({
  isWarm,
  waitForFonts,
  attach,
  viewportSettled = () => true,
}: {
  isWarm: () => boolean;
  waitForFonts: () => Promise<void>;
  attach: () => void;
  viewportSettled?: () => boolean;
}) {
  let wanted = false;
  let focused = false;
  let disposed = false;
  let attached = false;
  let fonts: "idle" | "waiting" | "ready" = "idle";
  let pending: { focused: boolean; cancel: () => void } | undefined;

  const cancel = () => {
    pending?.cancel();
    pending = undefined;
  };
  const reveal = () => {
    pending = undefined;
    if (disposed || !wanted || attached) return;
    attached = true;
    attach();
  };
  const sync = () => {
    if (disposed || attached) return;
    if (!wanted) {
      cancel();
      return;
    }
    // A single selected warm card still opens and takes the keyboard immediately.
    if (isWarm() && focused) {
      cancel();
      reveal();
      return;
    }
    if (!isWarm() && fonts !== "ready") {
      if (fonts === "idle") {
        fonts = "waiting";
        void waitForFonts().then(() => {
          fonts = "ready";
          sync();
        });
      }
      return;
    }
    if (pending?.focused === focused) return;
    cancel();
    pending = {
      focused,
      cancel: queueTerminalFrame(
        reveal,
        focused ? "input" : "reveal",
        () => focused || viewportSettled(),
      ),
    };
  };

  return {
    update(nextWanted: boolean, nextFocused: boolean) {
      wanted = nextWanted;
      focused = nextFocused;
      sync();
    },
    dispose() {
      disposed = true;
      cancel();
    },
  };
}
