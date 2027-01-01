import { useCallback, useEffect } from "react";

import type { BotSummary, ChannelSummary } from "@/bindings";
import { BotAvatar } from "@/bots/BotAvatar";
import { channelThread } from "@/bots/bot-chat-store";
import { HostAsks } from "@/bots/HostAsks";
import { useChatStore } from "@/chat/chat-store";
import { ChatView } from "@/chat/ChatView";

/** A channel across the main area: the chat, with each of its bots named over what it says. */
export function ChannelChat({
  channel,
  bots,
}: {
  channel: ChannelSummary;
  bots: BotSummary[];
}) {
  const chat = channelThread(channel.id);

  useEffect(() => {
    const chats = useChatStore.getState();
    chats.showBot(chat);
    void chats.openChannel(channel.id);
    return () => useChatStore.getState().showBot(undefined);
  }, [chat, channel.id]);

  // Stable while the bots are the same, so rows are not drawn again.
  const voice = useCallback(
    (id: string, speaking = false) => {
      const bot = bots.find((entry) => entry.id === id);
      const name = bot?.name ?? id;
      return {
        name,
        mark: (
          <BotAvatar
            name={name}
            seed={id}
            color={bot?.color ?? "graphite"}
            situation={speaking ? "thinking" : "ready"}
          />
        ),
      };
    },
    [bots],
  );

  return (
    <ChatView
      bot={{
        chat,
        name: `#${channel.name}`,
        // What a host's member asked for, which only this card can decide.
        extra: channel.members
          .filter((member) => member.includes("@"))
          .map((member) => (
            <HostAsks
              key={member}
              bot={member}
              chat={chat}
              // A host knows a channel kept here as `desk.<id>`.
              session={
                channel.id.includes("@")
                  ? `ch-${channel.id.split("@")[0]}`
                  : `ch-desk.${channel.id}`
              }
            />
          )),
        mark: (
          <span
            aria-hidden="true"
            className="grid size-10 place-items-center rounded-lg bg-muted text-lg text-muted-foreground"
          >
            #
          </span>
        ),
        voice,
      }}
    />
  );
}
