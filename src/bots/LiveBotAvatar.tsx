import type { ComponentProps } from "react";

import { BotAvatar } from "@/bots/BotAvatar";
import { useBotSituation } from "@/bots/use-bot-status";

/** The avatar of a bot, saying where it stands right now. */
export function LiveBotAvatar(
  props: Omit<ComponentProps<typeof BotAvatar>, "situation"> & { seed: string },
) {
  return <BotAvatar {...props} situation={useBotSituation(props.seed)} />;
}
