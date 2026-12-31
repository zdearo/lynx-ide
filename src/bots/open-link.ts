import { toast } from "sonner";
import { commands } from "@/bindings";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

/** Opens a link in the browser, so the app's own window stays where it is. */
export function openLink(url: string) {
  unwrap(commands.openLink(url)).catch((error: unknown) =>
    toast.error(copy.bots.chat.linkFailed, {
      description: errorMessage(error),
    }),
  );
}
