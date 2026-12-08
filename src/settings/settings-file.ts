import { toast } from "sonner";

import { commands } from "@/bindings";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";
import { settingsPageCopy as text } from "@/ui-copy/settings-page";

export async function openConfigFile() {
  try {
    await unwrap(commands.openConfigFile());
  } catch (error) {
    toast.error(copy.settings.file.openFailed, {
      description: errorMessage(error),
      toasterId: "settings",
    });
  }
}

export async function copyConfigPath(path: string) {
  try {
    await navigator.clipboard.writeText(path);
    toast.success(text.copied, { toasterId: "settings" });
  } catch {
    toast.error(text.copyFailed, { toasterId: "settings" });
  }
}
