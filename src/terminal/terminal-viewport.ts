import { createContext } from "react";
import { wakeTerminalFrames } from "@/terminal/terminal-frame-queue";

const QUIET_MS = 100;

type Camera = { x: number; y: number; zoom: number };

/** One clock per Team. Camera notifications can repeat without actually moving the map. */
export function createTerminalViewport() {
  let camera: Camera | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;

  return {
    settled: () => timer === undefined,
    update(next: Camera) {
      if (
        camera?.x === next.x &&
        camera.y === next.y &&
        camera.zoom === next.zoom
      ) {
        return;
      }
      const first = camera === undefined;
      camera = { ...next };
      if (first) return;
      clearTimeout(timer);
      timer = setTimeout(() => {
        timer = undefined;
        wakeTerminalFrames();
      }, QUIET_MS);
    },
    reset() {
      clearTimeout(timer);
      timer = undefined;
      camera = undefined;
      wakeTerminalFrames();
    },
  };
}

export const TerminalViewport = createContext<ReturnType<
  typeof createTerminalViewport
> | null>(null);
