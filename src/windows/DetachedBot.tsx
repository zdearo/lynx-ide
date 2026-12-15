import { DetachedBotView } from "@/bots/DetachedBotView";

/** A bot claimed by a secondary window: the same conversation and workers, shown only there. */
export function DetachedBot({ botId }: { botId: string }) {
  return <DetachedBotView botId={botId} />;
}
