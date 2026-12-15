import { commands, events } from "@/bindings";
import { unwrap } from "@/lib/ipc-result";
import type { WindowClaim, WindowSnapshot } from "@/windows/window-types";

export const windowClient = {
  snapshot(): Promise<WindowSnapshot> {
    return unwrap(commands.windowSnapshot());
  },
  move(
    claim: WindowClaim,
    targetLabel: string | null,
  ): Promise<WindowSnapshot> {
    return unwrap(commands.windowMove(claim, targetLabel));
  },
  async focus(label: string): Promise<void> {
    await unwrap(commands.windowFocus(label));
  },
  ready(label: string): Promise<WindowSnapshot> {
    return unwrap(commands.windowReady(label));
  },
  release(label: string): Promise<WindowSnapshot> {
    return unwrap(commands.windowRelease(label));
  },
  listen(listener: (snapshot: WindowSnapshot) => void): Promise<() => void> {
    return events.lynxWindowsChanged.listen(({ payload }) => listener(payload));
  },
};
