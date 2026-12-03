import type { AppConfig } from "@/bindings";
import { currentConfig, useConfigStore } from "@/config/config-store";

let queue = Promise.resolve();

/** Build a whole-config save from the latest snapshot after earlier edits have settled. */
export function updateSettings(
  edit: (before: AppConfig) => AppConfig,
): Promise<void> {
  const next = queue.then(async () => {
    const before = currentConfig();
    const after = edit(before);
    if (before !== after) await useConfigStore.getState().save(after);
  });
  queue = next.catch(() => undefined);
  return next;
}
