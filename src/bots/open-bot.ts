import { toast } from "sonner";

import { useHomeBotsStore } from "@/bots/home-bots-store";
import { errorMessage } from "@/lib/error-message";
import { copy } from "@/ui-copy";
import { ownerOfBot } from "@/windows/window-ownership";
import { useWindowStore } from "@/windows/window-store";

/** Puts a bot's chat in the centre, or brings forward the window that has it. */
export function openBot(id: string, onNavigate?: () => void) {
  const windows = useWindowStore.getState();
  const owner = ownerOfBot(windows.windows, id);
  if (owner !== windows.label) {
    void windows.focus(owner).catch((error: unknown) => {
      toast.error(copy.windows.showFailed, {
        description: errorMessage(error),
      });
    });
    return;
  }
  useHomeBotsStore.getState().show(id);
  onNavigate?.();
}
