import { useEffect } from "react";
import {
  CircleNotchIcon,
  HashIcon,
  DesktopTowerIcon,
  PushPinSlashIcon,
  QuestionIcon,
} from "@phosphor-icons/react";
import { toast } from "sonner";

import { botHostId } from "@/remote/worktree-key";
import { useRemoteStore } from "@/remote/remote-ipc";
import { LiveBotAvatar } from "@/bots/LiveBotAvatar";
import { botAnswering, useBotChatStore } from "@/bots/bot-chat-store";
import { useBotsStore } from "@/bots/bots-store";
import { useHomeBotsStore, type PinKey } from "@/bots/home-bots-store";
import { openBot } from "@/bots/open-bot";
import { useBotStatus } from "@/bots/use-bot-status";
import { usePins } from "@/bots/use-pins";
import { useChatStore } from "@/chat/chat-store";
import { PlusIcon } from "@/components/icons/line-icons";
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
import { botOfItem } from "@/inbox/inbox-items";
import { useInboxItems } from "@/inbox/use-inbox-items";
import { errorMessage } from "@/lib/error-message";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";
import { windowContentFilter } from "@/windows/window-ownership";
import { useWindowStore } from "@/windows/window-store";

const square =
  "flex aspect-square w-full flex-col items-center justify-center gap-1 rounded-lg bg-muted/40 px-1 outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring";

/** The bots and channels pinned to Home. Nothing pinned, nothing shown. */
export function PinnedBots({ onNavigate }: { onNavigate?: () => void }) {
  const bots = useBotsStore((state) => state.bots);
  const channels = useBotsStore((state) => state.channels);
  const load = useBotsStore((state) => state.load);
  const loadChannels = useBotsStore((state) => state.loadChannels);
  const windows = useWindowStore((state) => state.windows);
  const windowLabel = useWindowStore((state) => state.label);
  const pins = usePins();
  const items = useInboxItems();
  const text = copy.bots;

  // Read here even with nothing pinned: the inbox and the bar name bots from these lists.
  useEffect(() => {
    load().catch((error: unknown) =>
      toast.error(text.loadFailed, { description: errorMessage(error) }),
    );
  }, [load, text.loadFailed]);
  useEffect(() => {
    loadChannels().catch((error: unknown) =>
      toast.error(text.channels.loadFailed, {
        description: errorMessage(error),
      }),
    );
  }, [loadChannels, text.channels.loadFailed]);

  const own = windowContentFilter(windows, windowLabel).bots;
  const squares = pins.shown.flatMap<{
    key: PinKey;
    id: string;
    name: string;
    color?: string;
  }>((key) => {
    const bot = bots?.find((entry) => `bot:${entry.id}` === key);
    if (bot)
      return own === null || own.has(bot.id)
        ? [{ key, id: bot.id, name: bot.name, color: bot.color }]
        : [];
    const channel = channels?.find((entry) => `channel:${entry.id}` === key);
    return channel ? [{ key, id: channel.id, name: channel.name }] : [];
  });
  if (squares.length === 0) return null;

  const unpinned = [
    ...(bots ?? [])
      .filter((bot) => own === null || own.has(bot.id))
      .map((bot) => ({ key: `bot:${bot.id}` as const, label: bot.name })),
    ...(channels ?? []).map((channel) => ({
      key: `channel:${channel.id}` as const,
      label: `#${channel.name}`,
    })),
  ].filter(({ key }) => !pins.shown.includes(key));

  return (
    <ul
      role="list"
      aria-label={text.pinned.title}
      className="grid grid-cols-3 gap-1.5 px-2 pt-2"
    >
      {squares.map(({ key, ...entry }) => (
        <li key={key} className="relative min-w-0">
          <Square
            {...entry}
            pin={key}
            needsYou={items.some(
              (item) =>
                (item.kind === "needsYou" || item.kind === "permission") &&
                botOfItem(item) === key,
            )}
            onNavigate={onNavigate}
          />
        </li>
      ))}
      {!pins.full && unpinned.length > 0 && (
        <li className="min-w-0">
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <button
                type="button"
                aria-label={text.pinned.add}
                className={cn(
                  square,
                  "text-muted-foreground/60 hover:text-foreground",
                )}
              >
                <PlusIcon />
              </button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="start" className="min-w-44">
              {unpinned.map(({ key, label }) => (
                <DropdownMenuItem key={key} onSelect={() => pins.pin(key)}>
                  {label}
                </DropdownMenuItem>
              ))}
            </DropdownMenuContent>
          </DropdownMenu>
        </li>
      )}
    </ul>
  );
}

function Square({
  pin,
  id,
  name,
  color,
  needsYou,
  onNavigate,
}: {
  pin: PinKey;
  id: string;
  name: string;
  /** Absent on a channel. */
  color?: string;
  needsYou: boolean;
  onNavigate?: () => void;
}) {
  const channel = color === undefined;
  const host = useRemoteStore(
    (state) => state.hosts.find((entry) => entry.id === botHostId(id))?.label,
  );
  const current = useHomeBotsStore((state) => state.open);
  const selected = useBotsStore(
    (state) => (channel ? state.selectedChannelId : state.selectedId) === id,
  );
  const status = useBotStatus(channel ? null : id);
  const answering = useBotChatStore(
    (state) => !channel && botAnswering(state, id),
  );
  const busy = useChatStore((state) => !!state.transcripts[pin]?.busy);
  const state =
    needsYou || status === "needsYou"
      ? "needsYou"
      : answering || busy || status === "working" || status === "waiting"
        ? "working"
        : null;
  const Mark = state === "needsYou" ? QuestionIcon : CircleNotchIcon;
  const unpin = useHomeBotsStore.getState().unpin;
  const entry = {
    onSelect: () => unpin(pin),
    children: (
      <>
        <PushPinSlashIcon aria-hidden />
        {copy.bots.pinned.unpin}
      </>
    ),
  };
  const statusId = `pinned-${pin}-status`;

  return (
    <ContextMenu>
      <ContextMenuTrigger asChild>
        <button
          type="button"
          aria-label={name}
          aria-describedby={state ? statusId : undefined}
          aria-current={current && selected ? "true" : undefined}
          title={[name, host].filter(Boolean).join(" · ")}
          onClick={() => {
            if (!channel) return openBot(id, onNavigate);
            useHomeBotsStore.getState().showChannel(id);
            onNavigate?.();
          }}
          className={cn(
            square,
            current && selected && "bg-sidebar-accent hover:bg-sidebar-accent",
          )}
        >
          {channel ? (
            <span
              aria-hidden
              className="grid size-12 place-items-center text-muted-foreground"
            >
              <HashIcon className="size-7" />
            </span>
          ) : (
            <LiveBotAvatar name={name} seed={id} color={color} size="xl" />
          )}
          <span className="w-full truncate text-center text-meta">{name}</span>
          {/* Only a mark fits: the name of the machine is in the tooltip. */}
          {host && (
            <DesktopTowerIcon
              aria-label={host}
              className="absolute top-1.5 left-1.5 size-3 text-muted-foreground"
            />
          )}
          {/* In the corner, clear of the face. */}
          {state && (
            <span
              data-pinned-status={state}
              className="absolute top-1.5 right-1.5 text-agent"
            >
              <Mark
                aria-hidden
                weight="bold"
                className={cn(
                  "size-3",
                  state === "working" &&
                    "animate-spin motion-reduce:animate-none",
                )}
              />
              <span id={statusId} className="sr-only">
                {copy.bots.status[state]}
              </span>
            </span>
          )}
        </button>
      </ContextMenuTrigger>
      <ContextMenuContent className="min-w-44">
        <ContextMenuItem {...entry} />
      </ContextMenuContent>
    </ContextMenu>
  );
}
