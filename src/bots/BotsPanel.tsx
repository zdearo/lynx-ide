import { BotMachine, useWatchMachines } from "@/remote/MachineBadge";
import { botHostId } from "@/remote/worktree-key";
import { BotStatusMark } from "@/bots/BotStatus";
import { useBotStatus } from "@/bots/use-bot-status";
import { useEffect, useId, useMemo, useState, type ReactNode } from "react";
import {
  DotsThreeIcon,
  MagnifyingGlassIcon,
  PowerIcon,
  PushPinIcon,
  PushPinSlashIcon,
} from "@phosphor-icons/react";
import { toast } from "sonner";

import type { BotMessagePreview, BotSummary } from "@/bindings";
import { LiveBotAvatar } from "@/bots/LiveBotAvatar";
import { lastPreviewMessage, previewText } from "@/bots/bot-message-preview";
import { ChannelDialog } from "@/bots/ChannelDialog";
import { botAnswering, useBotChatStore } from "@/bots/bot-chat-store";
import { useBotPreviewStore } from "@/bots/bot-preview-store";
import { useHomeBotsStore, type PinKey } from "@/bots/home-bots-store";
import { openBot } from "@/bots/open-bot";
import { usePins } from "@/bots/use-pins";
import { useBotsStore } from "@/bots/bots-store";
import { CaretRightIcon, PlusIcon } from "@/components/icons/line-icons";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { ScrollArea } from "@/components/ui/scroll-area";
import { SidebarSearch } from "@/components/SidebarSearch";
import { useConfigStore } from "@/config/config-store";
import { useDialogStore } from "@/dialog-store";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";
import { WindowOwnerBadge } from "@/windows/WindowOwnerBadge";
import { WindowMenu } from "@/windows/WindowMenu";
import { ownerOfBot, windowContentFilter } from "@/windows/window-ownership";
import { useWindowStore } from "@/windows/window-store";

const rowContent =
  "flex w-full min-w-0 items-center gap-2 rounded-md px-1.5 text-left outline-none";
// One ring around the whole row, only when the name button has focus.
const rowFrame = (selected: boolean) =>
  cn(
    "group relative flex min-w-0 items-center rounded-md hover:bg-sidebar-accent/50 has-[>button:focus-visible]:ring-2 has-[>button:focus-visible]:ring-ring",
    selected && "bg-sidebar-accent hover:bg-sidebar-accent",
  );

/** Pin or unpin, on the row's ⋯ and on right click. */
function PinMenu({
  pin,
  name,
  extra,
  turnOff,
  children,
}: {
  pin: PinKey;
  name: string;
  extra?: ReactNode;
  /** Only the Lynx bot can be turned off. */
  turnOff?: () => void;
  children: (more: ReactNode) => ReactNode;
}) {
  const pins = usePins();
  const pinned = pins.shown.includes(pin);
  const text = copy.bots.pinned;
  const entry = {
    disabled: !pinned && pins.full,
    onSelect: () => (pinned ? pins.unpin(pin) : pins.pin(pin)),
    children: (
      <>
        {pinned ? (
          <PushPinSlashIcon aria-hidden />
        ) : (
          <PushPinIcon aria-hidden />
        )}
        {pinned ? text.unpin : pins.full ? text.full : text.pin}
      </>
    ),
  };
  return (
    <ContextMenu>
      <ContextMenuTrigger asChild>
        <div>
          {children(
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <TooltipIconButton
                  size="icon-xs"
                  label={copy.bots.actions(name)}
                  // Beside the panel, so it never covers the next row.
                  tooltipSide="right"
                  // Over the state, which gives way to it.
                  className="absolute right-1 opacity-0 group-hover:opacity-100 focus-visible:opacity-100 data-[state=open]:opacity-100"
                >
                  <DotsThreeIcon />
                </TooltipIconButton>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end" className="min-w-44">
                <DropdownMenuItem {...entry} />
                {turnOff && (
                  <DropdownMenuItem onSelect={turnOff}>
                    <PowerIcon aria-hidden />
                    {copy.bots.lynx.turnOff}
                  </DropdownMenuItem>
                )}
                {extra && (
                  <WindowMenu claim={{ kind: "bot", id: pin.slice(4) }} />
                )}
              </DropdownMenuContent>
            </DropdownMenu>,
          )}
        </div>
      </ContextMenuTrigger>
      <ContextMenuContent className="min-w-44">
        <ContextMenuItem {...entry} />
        {turnOff && (
          <ContextMenuItem onSelect={turnOff}>
            <PowerIcon aria-hidden />
            {copy.bots.lynx.turnOff}
          </ContextMenuItem>
        )}
        {extra}
      </ContextMenuContent>
    </ContextMenu>
  );
}

async function turnLynxOff() {
  const { snapshot, save } = useConfigStore.getState();
  const config = snapshot?.config;
  if (!config) return;
  try {
    await save({
      ...config,
      bots: { ...config.bots, lynx: { enabled: false } },
    });
    await useBotsStore.getState().load();
  } catch (error) {
    toast.error(copy.bots.lynx.turnOffFailed, {
      description: errorMessage(error),
    });
  }
}

/** The Bots view: picking a bot or a channel puts its chat in the centre. */
export function BotsPanel({ onNavigate }: { onNavigate?: () => void }) {
  const bots = useBotsStore((state) => state.bots);
  const channels = useBotsStore((state) => state.channels);
  const selectedId = useBotsStore((state) => state.selectedId);
  const selectedChannelId = useBotsStore((state) => state.selectedChannelId);
  const load = useBotsStore((state) => state.load);
  const loadChannels = useBotsStore((state) => state.loadChannels);
  const askBotWizard = useDialogStore((state) => state.askBotWizard);
  const [creating, setCreating] = useState(false);
  /** Undefined means the search field is closed. */
  const [query, setQuery] = useState<string>();
  const searchId = useId();
  const previews = useBotPreviewStore((state) => state.previews);
  const windows = useWindowStore((state) => state.windows);
  const windowLabel = useWindowStore((state) => state.label);
  useWatchMachines((bots ?? []).flatMap((bot) => botHostId(bot.id) ?? []));
  const botFilter = useMemo(
    () => windowContentFilter(windows, windowLabel).bots,
    [windows, windowLabel],
  );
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

  const wanted = (query ?? "").trim().toLowerCase();
  const matches = (name: string) => name.toLowerCase().includes(wanted);
  const shown = bots
    ?.filter((bot) => botFilter === null || botFilter.has(bot.id))
    .filter((bot) => matches(bot.name));
  // Lynx's own bot stands apart, above everything.
  const lynx = shown?.find((bot) => bot.builtin);
  // Bots of one team sit together; a bot with no team comes first.
  const sorted = shown
    ?.filter((bot) => !bot.builtin)
    .sort(
      (a, b) =>
        (a.team ?? "").localeCompare(b.team ?? "") ||
        a.name.localeCompare(b.name),
    );
  const listedChannels = (channels ?? []).filter((channel) =>
    matches(channel.name),
  );

  return (
    <ScrollArea className="h-full bg-sidebar text-sidebar-foreground">
      {lynx && (
        // Its own filled card, so it does not read as one more bot of the list.
        <div className="m-2 mb-1 rounded-lg bg-muted/40">
          <BotRow
            bot={lynx}
            selected={lynx.id === selectedId}
            onSelect={() => openBot(lynx.id, onNavigate)}
            saved={previews?.find((preview) => preview.bot === lynx.id)}
            previewsLoaded={previews !== null}
          />
        </div>
      )}

      <Section
        id="bots"
        title={text.title}
        action={
          <>
            <TooltipIconButton
              size="icon-xs"
              label={text.sidebar.search}
              aria-expanded={query !== undefined}
              aria-controls={searchId}
              onClick={() => setQuery(query === undefined ? "" : undefined)}
            >
              <MagnifyingGlassIcon />
            </TooltipIconButton>
            <TooltipIconButton
              size="icon-xs"
              label={text.newBot}
              onClick={() => askBotWizard(true)}
            >
              <PlusIcon />
            </TooltipIconButton>
          </>
        }
      >
        <div id={searchId} hidden={query === undefined} className="px-2 pb-1">
          {query !== undefined && (
            <SidebarSearch
              compact
              autoFocus
              value={query}
              aria-label={text.sidebar.search}
              placeholder={text.sidebar.search}
              autoComplete="off"
              onChange={(event) => setQuery(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Escape") setQuery(undefined);
              }}
            />
          )}
        </div>
        {bots?.every((bot) => bot.builtin) && (
          <p className="px-3 pb-2 text-meta text-muted-foreground">
            {text.none}
          </p>
        )}
        {sorted && sorted.length > 0 && (
          <ul
            role="list"
            aria-label={text.title}
            className="grid grid-cols-1 gap-0.5 px-2 pb-1"
          >
            {sorted.map((bot) => (
              <li key={bot.id}>
                <BotRow
                  bot={bot}
                  selected={bot.id === selectedId}
                  onSelect={() => openBot(bot.id, onNavigate)}
                  saved={previews?.find((preview) => preview.bot === bot.id)}
                  previewsLoaded={previews !== null}
                />
              </li>
            ))}
          </ul>
        )}
      </Section>

      <Section
        id="channels"
        title={channelText.title}
        action={
          <TooltipIconButton
            size="icon-xs"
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
          className="grid grid-cols-1 gap-0.5 px-2 pb-1"
        >
          {listedChannels.map((channel) => {
            const selected = channel.id === selectedChannelId;
            return (
              <li key={channel.id}>
                <PinMenu pin={`channel:${channel.id}`} name={channel.name}>
                  {(more) => (
                    <div className={rowFrame(selected)}>
                      <button
                        type="button"
                        aria-current={selected ? "true" : undefined}
                        onClick={() => {
                          useHomeBotsStore.getState().showChannel(channel.id);
                          onNavigate?.();
                        }}
                        className={cn(rowContent, "h-7")}
                      >
                        {/* As wide as a bot's face, so the names line up. */}
                        <span
                          aria-hidden="true"
                          className="w-8 shrink-0 text-center text-muted-foreground"
                        >
                          #
                        </span>
                        <span className="min-w-0 flex-1 truncate pr-6 text-ui">
                          {channel.name}
                        </span>
                      </button>
                      {more}
                    </div>
                  )}
                </PinMenu>
              </li>
            );
          })}
        </ul>
      </Section>

      {creating && bots !== null && (
        <ChannelDialog bots={bots} onClose={() => setCreating(false)} />
      )}
    </ScrollArea>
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
  const status = useBotStatus(bot.id);
  const state =
    status && status !== "ready" ? status : answering ? "working" : null;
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
    <PinMenu
      pin={`bot:${bot.id}`}
      name={bot.name}
      turnOff={bot.builtin ? () => void turnLynxOff() : undefined}
      extra={
        <WindowMenu claim={{ kind: "bot", id: bot.id }} variant="context" />
      }
    >
      {(more) => (
        <div className={rowFrame(selected)}>
          <button
            type="button"
            aria-label={bot.name}
            aria-describedby={[state && statusId, bot.team && teamId, previewId]
              .filter(Boolean)
              .join(" ")}
            aria-current={selected ? "true" : undefined}
            onClick={onSelect}
            className={cn(rowContent, "min-h-11 py-1")}
          >
            <LiveBotAvatar
              name={bot.name}
              seed={bot.id}
              face={bot.face}
              color={bot.color}
              size="md"
            />
            <span className="grid min-w-0 flex-1">
              <span className="flex min-w-0 items-center gap-1.5">
                <span className="min-w-0 flex-1 truncate text-ui">
                  {bot.name}
                </span>
                <BotMachine bot={bot.id} />
                {owner !== windowLabel && <WindowOwnerBadge owner={owner} />}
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
            <span className="grid w-6 shrink-0 justify-items-center group-focus-within:invisible group-hover:invisible">
              {state && <BotStatusMark id={statusId} status={state} iconOnly />}
            </span>
          </button>
          {more}
        </div>
      )}
    </PinMenu>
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
    <section>
      <div className="flex h-9 items-center gap-0.5 pr-2 pl-2">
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
            className="group/title flex h-7 w-full min-w-0 items-center gap-1 rounded-md px-1.5 text-left text-meta text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
            onClick={toggle}
          >
            <span className="truncate">{title}</span>
            <CaretRightIcon
              aria-hidden="true"
              className={cn(
                "size-3 shrink-0 motion-safe:transition-transform",
                expanded &&
                  "rotate-90 opacity-0 group-hover/title:opacity-100 group-focus-visible/title:opacity-100",
              )}
            />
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
