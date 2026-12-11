import { useEffect, useId, useState, type ReactNode } from "react";
import { toast } from "sonner";

import type { BotMessagePreview, BotSummary } from "@/bindings";
import { BotAvatar } from "@/bots/BotAvatar";
import { lastPreviewMessage, previewText } from "@/bots/bot-message-preview";
import { ChannelDialog } from "@/bots/ChannelDialog";
import { botAnswering, useBotChatStore } from "@/bots/bot-chat-store";
import { useBotPreviewStore } from "@/bots/bot-preview-store";
import { ThreadSidebar } from "@/bots/ThreadSidebar";
import { useBotsStore } from "@/bots/bots-store";
import { PlusIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { ScrollArea } from "@/components/ui/scroll-area";
import { useDialogStore } from "@/dialog-store";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";

const row = (selected: boolean) =>
  cn(
    "flex w-full min-w-0 items-center gap-2.5 rounded-md px-2 py-1.5 text-left outline-none hover:bg-sidebar-accent focus-visible:ring-2 focus-visible:ring-ring",
    selected && "bg-sidebar-accent",
  );

/** The Bots view: the channels to talk in, then the bots, each with its team beside it. */
export function BotsPanel({ onNavigate }: { onNavigate?: () => void }) {
  const bots = useBotsStore((state) => state.bots);
  const channels = useBotsStore((state) => state.channels);
  const selectedId = useBotsStore((state) => state.selectedId);
  const selectedChannelId = useBotsStore((state) => state.selectedChannelId);
  const select = useBotsStore((state) => state.select);
  const selectChannel = useBotsStore((state) => state.selectChannel);
  const load = useBotsStore((state) => state.load);
  const loadChannels = useBotsStore((state) => state.loadChannels);
  const askBotWizard = useDialogStore((state) => state.askBotWizard);
  const [creating, setCreating] = useState(false);
  const previews = useBotPreviewStore((state) => state.previews);
  const loadPreviews = useBotPreviewStore((state) => state.load);
  const previewRevision = useBotPreviewStore((state) => state.revision);
  const botsForPreview = bots?.length
    ? JSON.stringify(bots.map(({ id }) => id).sort())
    : null;
  const text = copy.bots;
  const channelText = text.channels;

  useEffect(() => {
    load().catch((error: unknown) =>
      toast.error(text.loadFailed, { description: errorMessage(error) }),
    );
  }, [load, text.loadFailed]);

  useEffect(() => {
    loadChannels().catch((error: unknown) =>
      toast.error(channelText.loadFailed, { description: errorMessage(error) }),
    );
  }, [loadChannels, channelText.loadFailed]);

  useEffect(() => {
    if (botsForPreview === null) return;
    void loadPreviews(botsForPreview).catch(() => {
      // Live messages still supply previews if a saved read fails.
    });
  }, [botsForPreview, loadPreviews, previewRevision]);

  // Bots of one team sit together; a bot with no team comes first.
  const sorted = bots
    ?.slice()
    .sort(
      (a, b) =>
        (a.team ?? "").localeCompare(b.team ?? "") ||
        a.name.localeCompare(b.name),
    );

  return (
    <div className="flex h-full flex-col bg-sidebar text-sidebar-foreground">
      <ScrollArea className="min-h-0 flex-1 [&>div]:block!">
        <Section
          title={channelText.title}
          action={
            <TooltipIconButton
              label={channelText.newChannel}
              onClick={() => setCreating(true)}
            >
              <PlusIcon />
            </TooltipIconButton>
          }
        >
          {channels !== null && channels.length === 0 && (
            <p className="px-3 pb-2 text-meta text-muted-foreground">
              {channelText.none}
            </p>
          )}
          <ul
            role="list"
            aria-label={channelText.title}
            className="grid grid-cols-1 gap-0.5 px-2 pb-3"
          >
            {(channels ?? []).map((channel) => {
              const selected = channel.id === selectedChannelId;
              return (
                <li key={channel.id}>
                  <button
                    type="button"
                    aria-current={selected ? "true" : undefined}
                    onClick={() => {
                      selectChannel(channel.id);
                      onNavigate?.();
                    }}
                    className={row(selected)}
                  >
                    <span aria-hidden="true" className="text-muted-foreground">
                      #
                    </span>
                    <span className="min-w-0 truncate text-ui">
                      {channel.name}
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
        </Section>

        <Section
          title={text.title}
          action={
            <TooltipIconButton
              label={text.newBot}
              onClick={() => askBotWizard(true)}
            >
              <PlusIcon />
            </TooltipIconButton>
          }
        >
          {bots !== null && bots.length === 0 && (
            <p className="px-3 pb-2 text-meta text-muted-foreground">
              {text.none}
            </p>
          )}
          {sorted && sorted.length > 0 && (
            <ul
              role="list"
              aria-label={text.title}
              className="grid grid-cols-1 gap-0.5 px-2 pb-3"
            >
              {sorted.map((bot) => (
                <li key={bot.id}>
                  <BotRow
                    bot={bot}
                    selected={bot.id === selectedId}
                    onSelect={() => {
                      select(bot.id);
                      onNavigate?.();
                    }}
                    saved={previews?.find((preview) => preview.bot === bot.id)}
                    previewsLoaded={previews !== null}
                  />
                  {bot.id === selectedId && (
                    <ThreadSidebar bot={bot} onPicked={onNavigate} />
                  )}
                </li>
              ))}
            </ul>
          )}
        </Section>
      </ScrollArea>

      {creating && bots !== null && (
        <ChannelDialog bots={bots} onClose={() => setCreating(false)} />
      )}
    </div>
  );
}

function BotRow({
  bot,
  selected,
  onSelect,
  saved,
  previewsLoaded,
}: {
  bot: BotSummary;
  selected: boolean;
  onSelect: () => void;
  saved?: BotMessagePreview;
  previewsLoaded: boolean;
}) {
  const text = copy.bots.sidebar;
  const statusId = useId();
  const previewId = useId();
  const answering = useBotChatStore(
    (state) =>
      botAnswering(state, bot.id) ||
      Object.values(state.threads).some(
        ({ status }) =>
          status?.phase === "answering" && status.author === bot.id,
      ),
  );
  const live = useBotChatStore((state) => {
    const prefix = `bot:${bot.id}:`;
    let latest;
    for (const [key, thread] of Object.entries(state.threads)) {
      if (!key.startsWith(prefix) || !thread.messages) continue;
      const message = lastPreviewMessage(thread.messages);
      if (message && (!latest || latest.at <= message.at)) latest = message;
    }
    return latest;
  });
  const preview = live && (!saved || live.at >= saved.at) ? live : saved;
  const label = preview && previewText(preview);
  const summary = label
    ? preview?.author === "user"
      ? text.you(label)
      : label
    : previewsLoaded
      ? text.noMessages
      : null;

  return (
    <button
      type="button"
      aria-label={bot.name}
      aria-describedby={
        answering || bot.team ? `${statusId} ${previewId}` : previewId
      }
      aria-current={selected ? "true" : undefined}
      onClick={onSelect}
      className={cn(row(selected), "min-h-12")}
    >
      <BotAvatar
        name={bot.name}
        seed={bot.id}
        color={bot.color}
        size="md"
        working={answering}
      />
      <span className="grid min-w-0 flex-1 gap-0.5">
        <span className="flex min-w-0 items-center gap-1.5">
          <span className="min-w-0 flex-1 truncate text-ui font-medium">
            {bot.name}
          </span>
          {answering ? (
            <span
              id={statusId}
              className="flex shrink-0 items-center gap-1.5 text-meta text-foreground"
            >
              <span
                aria-hidden="true"
                className="size-1.5 rounded-full bg-current motion-safe:animate-pulse"
              />
              {text.working}
            </span>
          ) : (
            bot.team && (
              <span
                id={statusId}
                className="max-w-[40%] truncate text-meta text-muted-foreground"
              >
                {bot.team}
              </span>
            )
          )}
        </span>
        <span
          id={previewId}
          className="min-h-4 truncate text-meta text-muted-foreground"
        >
          {summary}
        </span>
      </span>
    </button>
  );
}

/** A labelled group of the panel: a heading with one action beside it, then its rows. */
function Section({
  title,
  action,
  children,
}: {
  title: string;
  action: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="pt-3">
      <div className="flex h-7 items-center justify-between pr-2 pl-3">
        <h2 className="text-xs font-medium text-muted-foreground">{title}</h2>
        {action}
      </div>
      {children}
    </div>
  );
}
