import { useEffect } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { toast } from "sonner";

import { commands } from "@/bindings";
import { useDialogStore } from "@/dialog-store";
import { errorMessage } from "@/lib/error-message";
import { windowScopeCopy } from "@/ui-copy/window-scope";
import { isMainWindowLabel } from "@/windows/window-identity";
import { useWindowStore } from "@/windows/window-store";
import { beforeSecondaryWindowClose } from "@/windows/window-transfer";

/** Closes the window for real, so the close request does not come back to the guard. */
export async function closeWindow(): Promise<void> {
  try {
    await getCurrentWindow().destroy();
  } catch {
    // Outside the app there is no window to close.
  }
}

const closingSecondary = new Set<string>();

/**
 * Gives a secondary window's content back and closes it, once at a time. Any failure keeps the
 * window open with its drafts and claims, tells the person why, and leaves closing to retry.
 */
export async function closeSecondaryWindow(label: string): Promise<boolean> {
  if (closingSecondary.has(label)) return false;
  closingSecondary.add(label);
  try {
    await beforeSecondaryWindowClose(label);
    await useWindowStore.getState().release();
  } catch (error) {
    toast.error(windowScopeCopy.closeFailed, {
      description: errorMessage(error),
    });
    return false;
  } finally {
    closingSecondary.delete(label);
  }
  await closeWindow();
  return true;
}

/**
 * Closing the main window while the daemon holds terminals asks first: they can stay running for
 * the next start, or end now. A secondary window gives its content back instead of quitting.
 */
export function useQuitGuard(): void {
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    try {
      getCurrentWindow()
        .onCloseRequested(async (event) => {
          const label = useWindowStore.getState().label;
          if (!isMainWindowLabel(label)) {
            event.preventDefault();
            await closeSecondaryWindow(label);
            return;
          }
          const status = await commands.ptyDaemonStatus();
          if (status.status !== "ok" || status.data.sessions === 0) return;
          event.preventDefault();
          useDialogStore.getState().askQuit(status.data.sessions);
        })
        .then((stop) => {
          unlisten = stop;
        })
        .catch(() => {
          // Outside the app there is no window to watch.
        });
    } catch {
      // Outside the app there is no window to watch.
    }
    return () => unlisten?.();
  }, []);
}
