import type { BotSummary, ChannelSummary } from "@/bindings";
import { channelThread } from "@/bots/bot-chat-store";
import { channelOriginsOf } from "@/bots/bot-origin";
import { BotWorkerProgress } from "@/bots/BotWorkerProgress";
import { Conversation } from "@/bots/Conversation";
import { useWorkerProgress } from "@/bots/use-worker-progress";
import { copy } from "@/ui-copy";

/** A channel across the main area. Each message names the member who wrote it. */
export function ChannelChat({
  channel,
  bots,
}: {
  channel: ChannelSummary;
  bots: BotSummary[];
}) {
  const text = copy.bots.channels;
  // The workers the channel's bots started here: each bot's turns in this channel, under the channel's namespace.
  const progress = useWorkerProgress(
    channelOriginsOf(channel.id, channel.members),
  );
  return (
    <>
      <BotWorkerProgress rows={progress} />
      <Conversation
        boundedHistory
        thread={channelThread(channel.id)}
        label={text.log(channel.name)}
        placeholder={text.placeholder(channel.name)}
        empty={text.empty(channel.name)}
        loadFailed={text.loadFailed}
        botOf={(speaker) => bots.find((bot) => bot.id === speaker) ?? null}
      />
    </>
  );
}
