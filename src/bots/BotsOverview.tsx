import { BotAvatar } from "@/bots/BotAvatar";
import { botStatus } from "@/bots/bot-status";
import { BotStatusMark } from "@/bots/BotStatus";
import { botAnswering, useBotChatStore } from "@/bots/bot-chat-store";
import { useBotsStore } from "@/bots/bots-store";
import { useHomeBotsStore } from "@/bots/home-bots-store";
import { openBot } from "@/bots/open-bot";
import { permissionPhrase } from "@/chat/activity-phrase";
import { useChatStore } from "@/chat/chat-store";
import { LynxMark } from "@/chat/LynxMark";
import { Button } from "@/components/ui/button";
import { useDialogStore } from "@/dialog-store";
import { pairOf } from "@/chat/chat-transcript";
import { botOfItem, waiting, type InboxItem } from "@/inbox/inbox-items";
import { useInboxStore } from "@/inbox/inbox-store";
import { useInboxItems } from "@/inbox/use-inbox-items";
import { copy } from "@/ui-copy";
import { windowContentFilter } from "@/windows/window-ownership";
import { useWindowStore } from "@/windows/window-store";

interface Line {
  key: string;
  /** Absent on a channel. */
  color?: string;
  id: string;
  name: string;
  detail: string;
  state: "needsYou" | "working" | "waiting" | "done";
  open: () => void;
}

const LINE_SITUATION = {
  needsYou: "needsYou",
  working: "thinking",
  waiting: "waiting",
  done: "unseen",
} as const;

/** The Bots view with nothing picked: what waits for the person and what the bots are doing. */
export function BotsOverview() {
  const bots = useBotsStore((state) => state.bots);
  const channels = useBotsStore((state) => state.channels);
  const items = useInboxItems();
  const transcripts = useChatStore((state) => state.transcripts);
  const workers = useChatStore((state) => state.workers);
  const chat = useBotChatStore();
  const windows = useWindowStore((state) => state.windows);
  const label = useWindowStore((state) => state.label);
  const own = windowContentFilter(windows, label).bots;

  const subjects = [
    ...(bots ?? [])
      .filter((bot) => own === null || own.has(bot.id))
      .map((bot) => ({ ...bot, key: `bot:${bot.id}`, color: bot.color })),
    ...(channels ?? []).map(({ id, name }) => ({
      id,
      name: `#${name}`,
      key: `channel:${id}`,
      color: undefined,
    })),
  ];
  const openSubject = (id: string, channel: boolean) => {
    if (channel) useHomeBotsStore.getState().showChannel(id);
    else openBot(id);
  };
  const openItem = (item: InboxItem, id: string) => {
    // A held run has no conversation: the inbox decides it.
    if (item.held) return useInboxStore.getState().select(item.key);
    const chat = item.origin ?? item.chatId ?? "";
    const pair = pairOf(chat.slice("channel:".length));
    if (chat.startsWith("channel:") && pair) {
      openBot(pair[0]);
      return useChatStore.getState().openPrivate(`bot:${pair[0]}:`, pair);
    }
    openSubject(id, chat.startsWith("channel:"));
    const thread = chat.startsWith("bot:") && chat.split(":")[2];
    if (thread) useBotsStore.getState().selectThread(id, thread);
  };

  const asked: Line[] = waiting(items).flatMap((item) => {
    const of = botOfItem(item);
    // A private conversation shows under the first of its bots.
    const pair = of && pairOf(of.slice("channel:".length));
    const key = pair ? `bot:${pair[0]}` : of;
    const subject = subjects.find((entry) => entry.key === key);
    if (!subject) return [];
    return {
      ...subject,
      key: item.key,
      name: pair ? item.place : subject.name,
      detail: item.permission
        ? permissionPhrase(item.permission.tool)
        : (item.title ?? ""),
      state: item.kind === "done" ? "done" : "needsYou",
      open: () => openItem(item, subject.id),
    };
  });
  const busy: Line[] = subjects.flatMap((subject) => {
    if (items.some((item) => botOfItem(item) === subject.key)) return [];
    const channel = subject.color === undefined;
    const status = channel
      ? transcripts[subject.key]?.busy && "working"
      : botAnswering(chat, subject.id)
        ? "working"
        : botStatus(
            Object.keys(transcripts).filter((id) =>
              id.startsWith(`${subject.key}:`),
            ),
            transcripts,
            workers,
          );
    if (status !== "working" && status !== "waiting") return [];
    return {
      ...subject,
      detail: "",
      state: status,
      open: () => openSubject(subject.id, channel),
    };
  });

  return (
    <div className="absolute inset-0 flex flex-col justify-center">
      <LynxMark>
        <h2 className="sr-only">{copy.bots.title}</h2>
      </LynxMark>
      {bots?.every((bot) => bot.builtin) && (
        <Button
          variant="secondary"
          className="self-center"
          onClick={() => useDialogStore.getState().askBotWizard(true)}
        >
          {copy.bots.createFirst}
        </Button>
      )}
      {/* Its own height, so the mark does not move with what is listed. */}
      <div className="h-[max(30vh,12rem)] shrink-0 overflow-y-auto">
        <Lines title={copy.inbox.needsYou} lines={asked} />
        <Lines title={copy.inbox.working} lines={busy} />
      </div>
    </div>
  );
}

function Lines({ title, lines }: { title: string; lines: Line[] }) {
  if (lines.length === 0) return null;
  return (
    <section className="mx-auto w-full max-w-4xl px-4 pt-4 animate-in fade-in duration-300 motion-reduce:animate-none">
      <h3 className="px-2.5 pb-1 text-ui text-muted-foreground">{title}</h3>
      <ul aria-label={title} className="grid grid-cols-1 gap-0.5">
        {lines.map((line) => (
          <li key={line.key}>
            <button
              type="button"
              onClick={line.open}
              className="flex h-7 w-full items-center gap-2.5 rounded-md px-2.5 text-left text-ui text-muted-foreground transition-colors outline-none hover:bg-muted hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring motion-reduce:transition-none"
            >
              {line.color === undefined ? (
                <span aria-hidden className="w-4 shrink-0 text-center">
                  #
                </span>
              ) : (
                <BotAvatar
                  name={line.name}
                  seed={line.id}
                  color={line.color}
                  size="xs"
                  situation={LINE_SITUATION[line.state]}
                />
              )}
              <span className="shrink-0 text-foreground">
                {line.name.replace(/^#/, "")}
              </span>
              <span className="min-w-0 flex-1 truncate">{line.detail}</span>
              {line.state !== "done" && <BotStatusMark status={line.state} />}
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}
