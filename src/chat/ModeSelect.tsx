import type { ChatMode } from "@/bindings";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useConfigStore } from "@/config/config-store";
import { copy } from "@/ui-copy";

import { defaultMode, useChatStore } from "./chat-store";

const MODES: ChatMode[] = ["all", "ask", "plan"];

/** How much the agent may do without asking. */
export function ModeSelect({
  chat,
  className,
}: {
  chat: string;
  className?: string;
}) {
  const picked = useChatStore((state) => state.modes[chat]);
  // Read again when the setting changes, for a conversation with no pick of its own.
  useConfigStore((state) => state.snapshot?.config.agents.launchMode);
  return (
    <Select
      value={picked ?? defaultMode()}
      onValueChange={(mode) =>
        useChatStore.getState().setMode(chat, mode as ChatMode)
      }
    >
      <SelectTrigger aria-label={copy.chat.modeLabel} className={className}>
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {MODES.map((mode) => (
          <SelectItem key={mode} value={mode}>
            {copy.chat.modes[mode]}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}
