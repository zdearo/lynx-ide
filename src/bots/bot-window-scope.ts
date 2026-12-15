import { MAIN_WINDOW_LABEL } from "@/windows/window-identity";
import { ownerOfBot } from "@/windows/window-ownership";
import type { WindowInfo } from "@/windows/window-types";

export type BotPlacement = "workspace" | "pane" | "elsewhere";

/**
 * Where a bot's conversation is shown: in the main workspace, as a pane of its own window,
 * or in another window. A bot claimed by a secondary window is never shown twice.
 */
export function botPlacement(
  windows: readonly WindowInfo[],
  label: string,
  botId: string,
): BotPlacement {
  if (ownerOfBot(windows, botId) !== label) return "elsewhere";
  return label === MAIN_WINDOW_LABEL ? "workspace" : "pane";
}
