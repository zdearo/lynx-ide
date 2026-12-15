import {
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { MagnifyingGlassIcon } from "@phosphor-icons/react";
import { toast } from "sonner";

import type { BotMessagePreview, BotSummary } from "@/bindings";
import { BotAvatar } from "@/bots/BotAvatar";
import { lastPreviewMessage, previewText } from "@/bots/bot-message-preview";
import { ChannelDialog } from "@/bots/ChannelDialog";
import { botAnswering, useBotChatStore } from "@/bots/bot-chat-store";
import { useBotPreviewStore } from "@/bots/bot-preview-store";
import { ThreadSidebar } from "@/bots/ThreadSidebar";
import { useBotsStore } from "@/bots/bots-store";
import { CaretRightIcon, PlusIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import { ScrollArea } from "@/components/ui/scroll-area";
import { useDialogStore } from "@/dialog-store";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";
import { WindowOwnerBadge } from "@/windows/WindowOwnerBadge";
import { WindowMenu } from "@/windows/WindowMenu";
import { ownerOfBot, windowContentFilter } from "@/windows/window-ownership";
import { useWindowStore } from "@/windows/window-store";

const rowContent =
  "flex w-full min-w-0 items-center gap-2.5 rounded-md px-2 py-1.5 text-left outline-none";
const row = (selected: boolean) =>
  cn(
    rowContent,
    "hover:bg-sidebar-accent focus-visible:ring-2 focus-visible:ring-ring",
    selected && "bg-sidebar-accent",
  );

/** The Bots view: the channels to talk in, then the bots, each with its team beside it. */
export function BotsPanel({ onNavigate }: { onNavigate?: () => void }) {
  const bots = useBotsStore((state) => state.bots);
  const channels = useBotsStore((state) => state.channels);
  const selectedId = useBotsStore((state) => state.selectedId);
  const selectedChannelId = useBotsStore((state) => state.selectedChannelId);
  const select = useBotsStore((state) => state.select);
  const createThread = useBotsStore((state) => state.createThread);
  const selectChannel = useBotsStore((state) => state.selectChannel);
  const load = useBotsStore((state) => state.load);
  const loadChannels = useBotsStore((state) => state.loadChannels);
  const askBotWizard = useDialogStore((state) => state.askBotWizard);
  const [creating, setCreating] = useState(false);
  const [search, setSearch] = useState<{ botId: string; query: string } | null>(
    null,
  );
  const searchId = useId();
  const searchButton = useRef<HTMLButtonElement>(null);
  const previews = useBotPreviewStore((state) => state.previews);
  const loadPreviews = useBotPreviewStore((state) => state.load);
  const previewRevision = useBotPreviewStore((state) => state.revision);
  const windows = useWindowStore((state) => state.windows);
  const windowLabel = useWindowStore((state) => state.label);
  const botFilter = useMemo(
    () => windowContentFilter(windows, windowLabel).bots,
    [windows, windowLabel],
  );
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

  async function startThread(botId: string) {
    try {
      await createThread(botId);
      setSearch((current) => (current?.botId === botId ? null : current));
      onNavigate?.();
    } catch (error) {
      toast.error(text.threads.createFailed, {
        description: errorMessage(error),
      });
    }
  }

  // Bots of one team sit together; a bot with no team comes first.
  const sorted = bots
    ?.slice()
    .filter((bot) => botFilter === null || botFilter.has(bot.id))
    .sort(
      (a, b) =>
        (a.team ?? "").localeCompare(b.team ?? "") ||
        a.name.localeCompare(b.name),
    );

  return (
    <div className="flex h-full flex-col bg-sidebar text-sidebar-foreground">
      <ScrollArea className="min-h-0 flex-1 [&>div]:block!">
        <Section
          id="channels"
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
                      setSearch(null);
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
          id="bots"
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
              {sorted.map((bot) => {
                const selected = bot.id === selectedId;
                const ownSearch = search?.botId === bot.id ? search : null;
                return (
                  <li key={bot.id}>
                    <BotRow
                      bot={bot}
                      selected={selected}
                      onSelect={() => {
                        const windowState = useWindowStore.getState();
                        const owner = ownerOfBot(windowState.windows, bot.id);
                        if (owner !== windowState.label) {
                          void windowState
                            .focus(owner)
                            .catch((error: unknown) => {
                              toast.error(copy.windows.showFailed, {
                                description: errorMessage(error),
                              });
                            });
                          return;
                        }
                        if (!selected) setSearch(null);
                        select(bot.id);
                        onNavigate?.();
                      }}
                      saved={previews?.find(
                        (preview) => preview.bot === bot.id,
                      )}
                      previewsLoaded={previews !== null}
                      actions={
                        selected && (
                          <>
                            <TooltipIconButton
                              ref={searchButton}
                              label={
                                ownSearch
                                  ? text.threads.hideSearch
                                  : text.threads.showSearch
                              }
                              aria-expanded={!!ownSearch}
                              aria-controls={searchId}
                              className="text-muted-foreground"
                              onClick={() =>
                                setSearch(
                                  ownSearch
                                    ? null
                                    : { botId: bot.id, query: "" },
                                )
                              }
                            >
                              <MagnifyingGlassIcon />
                            </TooltipIconButton>
                            <TooltipIconButton
                              label={text.threads.newThread}
                              className="text-muted-foreground"
                              onClick={() => void startThread(bot.id)}
                            >
                              <PlusIcon />
                            </TooltipIconButton>
                          </>
                        )
                      }
                    />
                    {selected && (
                      <ThreadSidebar
                        bot={bot}
                        onPicked={onNavigate}
                        searchId={searchId}
                        query={ownSearch?.query}
                        onQuery={(query) => setSearch({ botId: bot.id, query })}
                        onCloseSearch={() => {
                          setSearch(null);
                          searchButton.current?.focus({ preventScroll: true });
                        }}
                      />
                    )}
                  </li>
                );
              })}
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
  actions,
  onSelect,
  saved,
  previewsLoaded,
}: {
  bot: BotSummary;
  selected: boolean;
  actions?: ReactNode;
  onSelect: () => void;
  saved?: BotMessagePreview;
  previewsLoaded: boolean;
}) {
  const text = copy.bots.sidebar;
  const statusId = useId();
  const teamId = useId();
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
  const windows = useWindowStore((state) => state.windows);
  const windowLabel = useWindowStore((state) => state.label);
  const owner = ownerOfBot(windows, bot.id);
  const summary = label
    ? preview?.author === "user"
      ? text.you(label)
      : label
    : previewsLoaded
      ? text.noMessages
      : null;

  return (
    <ContextMenu>
      <ContextMenuTrigger asChild>
        <div
          className={cn(
            // Draw one ring around the whole row only when the name button has focus.
            "grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-center rounded-md hover:bg-sidebar-accent has-[>button:focus-visible]:ring-2 has-[>button:focus-visible]:ring-ring",
            selected && "bg-sidebar-accent",
          )}
        >
          <button
            type="button"
            aria-label={bot.name}
            aria-describedby={[
              answering && statusId,
              bot.team && teamId,
              previewId,
            ]
              .filter(Boolean)
              .join(" ")}
            aria-current={selected ? "true" : undefined}
            onClick={onSelect}
            className={cn(rowContent, "min-h-12")}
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
                {owner !== windowLabel && <WindowOwnerBadge owner={owner} />}
                {answering && (
                  <span id={statusId} className="sr-only">
                    {text.working}
                  </span>
                )}
                {bot.team && (
                  <span
                    id={teamId}
                    className="max-w-[40%] truncate text-meta text-muted-foreground"
                  >
                    {bot.team}
                  </span>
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
          {actions && (
            <div className="flex shrink-0 items-center pr-1.5">{actions}</div>
          )}
        </div>
      </ContextMenuTrigger>
      <ContextMenuContent className="min-w-44">
        <WindowMenu claim={{ kind: "bot", id: bot.id }} variant="context" />
      </ContextMenuContent>
    </ContextMenu>
  );
}

/** Collapsing a section affects navigation only, not the selected chat. */
function Section({
  id,
  title,
  action,
  children,
}: {
  id: "channels" | "bots";
  title: string;
  action: ReactNode;
  children: ReactNode;
}) {
  const contentId = useId();
  const storageKey = `lynx.bots.sidebar.${id}.collapsed`;
  const [expanded, setExpanded] = useState(() => {
    try {
      return localStorage.getItem(storageKey) !== "true";
    } catch {
      return true;
    }
  });

  function toggle() {
    setExpanded(!expanded);
    try {
      localStorage.setItem(storageKey, String(expanded));
    } catch {
      // The section still works if storage is unavailable.
    }
  }

  return (
    <section className="pt-3">
      <div className="flex h-7 items-center gap-1 px-2">
        <h2 className="min-w-0 flex-1">
          <button
            type="button"
            aria-expanded={expanded}
            aria-controls={contentId}
            aria-label={
              expanded
                ? copy.bots.sidebar.collapse(title)
                : copy.bots.sidebar.expand(title)
            }
            className="flex h-7 w-full min-w-0 items-center gap-1.5 rounded-md px-1.5 text-left text-meta font-medium text-muted-foreground outline-none hover:bg-sidebar-accent/60 hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
            onClick={toggle}
          >
            <CaretRightIcon
              aria-hidden="true"
              className={cn(
                "size-3 shrink-0 motion-safe:transition-transform",
                expanded && "rotate-90",
              )}
            />
            <span className="truncate">{title}</span>
          </button>
        </h2>
        {action}
      </div>
      <div id={contentId} hidden={!expanded}>
        {expanded && children}
      </div>
    </section>
  );
}
