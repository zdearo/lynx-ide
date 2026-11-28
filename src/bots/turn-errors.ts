import { IpcRequestError } from "@/lib/ipc-result";
import { copy } from "@/ui-copy";

/**
 * What a refused turn command says. The backend names the refusal by its kind, so the screen never reads
 * the English message: a queued message that already started, or a retry of a turn that was not interrupted,
 * each has its own line. Anything else keeps the `fallback`.
 */
export function turnErrorText(error: unknown, fallback: string): string {
  if (error instanceof IpcRequestError) {
    if (error.kind === "turnNotQueued") return copy.bots.chat.notQueued;
    if (error.kind === "turnNotInterrupted")
      return copy.bots.chat.notInterrupted;
  }
  return fallback;
}
