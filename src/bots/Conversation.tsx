import {
  Activity,
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { toast } from "sonner";

import { commands, type BotSummary, type ChatMessage } from "@/bindings";
import {
  isPending,
  refreshesBotsAfter,
  visibleDecisionMessages,
} from "@/bots/access-request-model";
import { useBotsStore } from "@/bots/bots-store";
import { CopyButton } from "@/bots/CopyButton";
import { AccessRequestCard } from "@/bots/AccessRequestCard";
import { useDecisionNavigation } from "@/bots/activity/decision-navigation";
import { BotRunActivity } from "@/bots/activity/BotRunActivity";
import {
  noActivity,
  observeBotActivity,
  useBotActivityStore,
} from "@/bots/activity/bot-activity-store";
import { BotAvatar } from "@/bots/BotAvatar";
import { BotComposer } from "@/bots/BotComposer";
import { BotMessageImage } from "@/bots/BotMessageImage";
import { SaveBotReport } from "@/bots/home/SaveBotReport";
import { ChatMarkdown } from "@/bots/BotMarkdown";
import {
  aroundMessage,
  extendHistory,
  historyRange,
  savedReadingPosition,
  saveReadingPosition,
  type HistoryPage,
  type ReadingPosition,
} from "@/bots/conversation-history";
import { createConversationScroll } from "@/bots/conversation-scroll";
import { BotReplyContent } from "@/bots/generated-ui/BotReplyContent";
import { atomicSpans, type AtomicSpan } from "@/bots/generated-ui/reply-blocks";
import {
  isWriting,
  streamKeyOf,
  queuedOf,
  threadOf,
  useBotChatStore,
  type AnswerStatus,
  type Thread,
} from "@/bots/bot-chat-store";
import { InterruptedNotice, QueuedTurns } from "@/bots/TurnNotices";
import { turnErrorText } from "@/bots/turn-errors";
import { dropStream, usePacedText } from "@/bots/use-streamed-text";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { PrivateMarker } from "@/chat/PrivateMarker";
import { copy } from "@/ui-copy";

import { TriggerDisclosure } from "@/bots/triggers/TriggerDisclosure";
import { botTriggers as triggerCopy } from "@/ui-copy/bot-triggers";

const TIME = new Intl.DateTimeFormat(undefined, {
  hour: "2-digit",
  minute: "2-digit",
});

const UNKNOWN_BOT: BotSummary = {
  id: "",
  name: copy.bots.chat.bot,
  color: "graphite",
  face: null,
  provider: "claude",
  model: null,
  team: null,
};

interface ConversationProps {
  /** The store key of the conversation: a bot's own chat, or a channel. */
  thread: string;
  label: string;
  placeholder: string;
  empty: string;
  loadFailed: string;
  /** Who wrote a bot message, by its speaker. Null for a reply nobody is named on yet. */
  botOf: (speaker: string | null) => BotSummary | null;
  /** Why the box cannot be written in right now, shown in its place. Absent: it can. */
  blocked?: string;
  /** Cards for decisions the person still owes the bot, shown just above the box. */
  approvals?: ReactNode;
  /** Let direct bot replies use the full column; channels keep the prose measure. */
  wideReplies?: boolean;
  /** Team skips presentation for an off-screen node, without pausing the bot. */
  renderActive?: boolean;
  /** The main view pages history and remembers where the person was reading. */
  boundedHistory?: boolean;
}

export function Conversation(props: ConversationProps) {
  return <ConversationThread key={props.thread} {...props} />;
}

/** The composer and the log have separate render budgets and subscriptions. */
function ConversationThread({
  thread: key,
  label,
  placeholder,
  empty,
  loadFailed,
  botOf,
  blocked,
  approvals,
  wideReplies = false,
  renderActive = true,
  boundedHistory = false,
}: ConversationProps) {
  const load = useBotChatStore((state) =>
    boundedHistory ? state.ensureHistory : state.load,
  );
  const viewport = useRef<HTMLDivElement>(null);
  const [scroll] = useState(createConversationScroll);
  const [hasOpened, setHasOpened] = useState(renderActive);
  if (renderActive && !hasOpened) setHasOpened(true);
  const jumpToTailRef = useRef<(() => void) | null>(null);
  const registerTail = useCallback((callback: (() => void) | null) => {
    jumpToTailRef.current = callback;
  }, []);
  const followLatest = useCallback(() => {
    jumpToTailRef.current?.();
    scroll.follow(viewport.current);
  }, [scroll]);

  useEffect(() => {
    if (!hasOpened) return;
    load(key).catch((error: unknown) =>
      toast.error(loadFailed, { description: errorMessage(error) }),
    );
  }, [hasOpened, key, load, loadFailed]);

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="min-h-0 flex-1">
        <Activity mode={renderActive ? "visible" : "hidden"}>
          {hasOpened && (
            <ConversationLog
              thread={key}
              label={label}
              empty={empty}
              botOf={botOf}
              allowRespond={blocked === undefined}
              wideReplies={wideReplies}
              active={renderActive}
              scroll={scroll}
              viewport={viewport}
              followLatest={followLatest}
              boundedHistory={boundedHistory}
              registerTail={registerTail}
            />
          )}
        </Activity>
      </div>
      {approvals}
      <ConversationStatus thread={key} botOf={botOf} />
      <BotComposer
        key={key}
        thread={key}
        placeholder={placeholder}
        blocked={blocked}
        onSend={followLatest}
      />
    </div>
  );
}

function ConversationStatus({
  thread,
  botOf,
}: Pick<ConversationProps, "thread" | "botOf">) {
  const status = useBotChatStore((state) => {
    const chat = threadOf(state, thread);
    return chat.thinking ? chat.status : null;
  });
  return (
    <div
      role="status"
      aria-live="polite"
      className="min-h-5 px-6 text-meta text-muted-foreground"
    >
      {status ? statusText(status, botOf) : ""}
    </div>
  );
}

interface ConversationLogProps extends Pick<
  ConversationProps,
  "thread" | "label" | "empty" | "botOf"
> {
  active: boolean;
  allowRespond: boolean;
  wideReplies: boolean;
  scroll: ReturnType<typeof createConversationScroll>;
  viewport: RefObject<HTMLDivElement | null>;
  followLatest: () => void;
  boundedHistory: boolean;
  registerTail: (callback: (() => void) | null) => void;
}

const ConversationLog = memo(function ConversationLog({
  thread: key,
  label,
  empty,
  botOf,
  allowRespond,
  wideReplies,
  active,
  scroll,
  viewport,
  followLatest,
  boundedHistory,
  registerTail,
}: ConversationLogProps) {
  const log = useRef<HTMLDivElement>(null);
  const jumpFromMenu = useRef(false);
  // While hidden, keep the last snapshot instead of reacting to incoming
  // deltas. Activity also pauses effects (including the live reply's pacer).
  const selectThread = useMemo(() => {
    const frozen = threadOf(useBotChatStore.getState(), key);
    return (state: ReturnType<typeof useBotChatStore.getState>) =>
      active ? threadOf(state, key) : frozen;
  }, [active, key]);
  const thread = useBotChatStore(selectThread);
  const [detached, setDetached] = useState<{
    messages: ChatMessage[];
    olderCursor: string | null;
    newerCursor: string | null;
  } | null>(null);
  const [readingHistory, setReadingHistory] = useState(false);
  const all = useMemo(() => {
    let messages = thread.messages ?? NO_MESSAGES;
    if (detached) {
      const current = new Map(messages.map((message) => [message.id, message]));
      const pending = new Map(
        thread.pendingRequests?.map((message) => [message.id, message]),
      );
      messages = detached.messages.flatMap((message) => {
        const newer = current.get(message.id) ?? pending.get(message.id);
        if (newer) return [newer];
        if (message.request && isPending(message.request)) return [];
        return [message];
      });
    }
    return visibleDecisionMessages(messages, thread.draining);
  }, [thread.messages, thread.pendingRequests, thread.draining, detached]);
  const [initialPosition] = useState(() =>
    boundedHistory ? savedReadingPosition(key) : undefined,
  );
  const [page, setPage] = useState<HistoryPage | null>(() =>
    initialPosition ? aroundMessage(all, initialPosition.id) : null,
  );
  const restore = useRef<(ReadingPosition & { focus?: boolean }) | null>(
    initialPosition ?? null,
  );
  const { range, rows, requests } = useMemo(() => {
    const range = boundedHistory
      ? historyRange(all, page)
      : { start: 0, end: all.length };
    const rows = boundedHistory ? all.slice(range.start, range.end) : all;
    const ids = new Set(rows.map(({ id }) => id));
    return {
      range,
      rows,
      requests: boundedHistory
        ? visibleDecisionMessages(
            [
              ...new Map(
                [...all, ...(thread.pendingRequests ?? [])].map((message) => [
                  message.id,
                  message,
                ]),
              ).values(),
            ],
            thread.draining,
          ).filter(
            (message) =>
              !ids.has(message.id) &&
              message.request &&
              isPending(message.request),
          )
        : NO_MESSAGES,
    };
  }, [all, boundedHistory, page, thread.pendingRequests, thread.draining]);
  const visibleReplyIds = useMemo(
    () =>
      rows
        .filter((row) => row.author !== "user" && !row.request)
        .map((row) => row.id),
    [rows],
  );
  useEffect(() => {
    if (active) return observeBotActivity(key, visibleReplyIds);
  }, [active, key, visibleReplyIds]);
  const browseEarlier = detached !== null || range.end < all.length;
  const older =
    range.start > 0 ||
    Boolean(detached ? detached.olderCursor : thread.olderCursor);
  const status = thread.status;
  const writer = thread.streamingAuthor ?? status?.author ?? null;
  const replying =
    thread.thinking &&
    (status === null ||
      status.phase === "answering" ||
      thread.streaming !== "");
  const isBot = key.startsWith("bot:");
  const writing = isWriting(thread);
  const queued = queuedOf(thread);
  const text = copy.bots.chat;

  // The local viewport is the only scroll target. The content can grow after
  // an IPC event, and resizing a canvas node or the composer changes the view.
  useLayoutEffect(() => {
    const element = viewport.current;
    const content = log.current;
    if (!active || !element || !content) return;
    scroll.revealed(element);
    const observer = new ResizeObserver(() => scroll.resized(element));
    observer.observe(content);
    observer.observe(element);
    return () => observer.disconnect();
  }, [active, scroll, viewport]);

  useLayoutEffect(() => {
    if (!active || !boundedHistory) return;
    const anchor = restore.current;
    const element = viewport.current;
    const row = anchor && log.current && findHistoryRow(log.current, anchor.id);
    if (!anchor || !element || !row) return;
    restore.current = null;
    scroll.restore(
      element,
      element.scrollTop +
        row.getBoundingClientRect().top -
        element.getBoundingClientRect().top -
        anchor.offset,
    );
    if (anchor.focus) row.focus({ preventScroll: true });
  }, [active, boundedHistory, page, rows, scroll, viewport]);

  useLayoutEffect(() => {
    if (!boundedHistory || !active) return;
    const element = viewport.current;
    const content = log.current;
    const tail = () => {
      restore.current = null;
      setDetached(null);
      setPage(null);
    };
    registerTail(tail);
    return () => {
      registerTail(null);
      if (element && content && element.clientHeight !== 0) {
        saveReadingPosition(
          key,
          !browseEarlier && scroll.following()
            ? null
            : firstVisibleRow(element, content),
        );
      }
    };
  }, [
    active,
    boundedHistory,
    browseEarlier,
    registerTail,
    key,
    scroll,
    viewport,
  ]);

  useEffect(() => {
    if (!active || !boundedHistory) return;
    const rendered = new Set(rows.map(({ id }) => id));
    for (const [id, streamId] of Object.entries(thread.draining)) {
      if (rendered.has(id)) continue;
      // These rows have no pacer to report completion. Show the finished text
      // when paging back instead of retaining an invisible stream indefinitely.
      dropStream(streamKeyOf(key, streamId));
      useBotChatStore.getState().settled(key, id);
    }
  }, [active, boundedHistory, key, rows, thread.draining]);

  function loadMore(direction: "older" | "newer") {
    if (!viewport.current || !log.current || readingHistory) return;
    const anchor = firstVisibleRow(viewport.current, log.current);
    const within =
      direction === "older" ? range.start > 0 : range.end < all.length;
    if (within) {
      restore.current = anchor;
      setPage(extendHistory(all, range, direction));
      return;
    }
    const older = direction === "older";
    const cursor = older ? detached?.olderCursor : detached?.newerCursor;
    if (detached && !cursor) return;
    if (!detached && !older) return;
    setReadingHistory(true);
    const load =
      detached && cursor
        ? unwrap(
            commands.botsConversationPage(
              key,
              older ? cursor : null,
              null,
              older ? null : cursor,
              30,
            ),
          ).then((result) => {
            setDetached({
              messages: older
                ? [...result.messages, ...detached.messages]
                : [...detached.messages, ...result.messages],
              olderCursor: older ? result.olderCursor : detached.olderCursor,
              newerCursor: older ? detached.newerCursor : result.newerCursor,
            });
            return result.messages;
          })
        : useBotChatStore.getState().loadOlder(key);
    void load
      .then((additional) => {
        if (!additional.length) return;
        // Loading the page may have already notified the store. Restore only in
        // the render that expands the visible range, not the interim snapshot.
        restore.current = anchor;
        setPage({
          first: older ? additional[0].id : all[range.start].id,
          last: older ? all[range.end - 1].id : (additional.at(-1)?.id ?? null),
        });
      })
      .catch((error: unknown) =>
        toast.error(copy.bots.chat.loadFailed, {
          description: errorMessage(error),
        }),
      )
      .finally(() => setReadingHistory(false));
  }

  const jumpToMessage = useCallback(
    (id: string) => {
      jumpFromMenu.current = true;
      restore.current = { id, offset: 8, focus: true };
      const wanted = aroundMessage(all, id);
      if (wanted) {
        setPage(wanted);
        return;
      }
      void useBotChatStore
        .getState()
        .readAround(key, id)
        .then(
          (result) => {
            if (restore.current?.id !== id) return;
            const next = aroundMessage(result.messages, id);
            if (!next) {
              restore.current = null;
              jumpFromMenu.current = false;
              toast.error(copy.bots.activity.unavailableDecision);
              return;
            }
            setDetached(result);
            setPage(next);
          },
          (error: unknown) => {
            if (restore.current?.id !== id) return;
            restore.current = null;
            jumpFromMenu.current = false;
            toast.error(copy.bots.chat.loadFailed, {
              description: errorMessage(error),
            });
          },
        );
    },
    [all, key],
  );

  useEffect(() => {
    if (!active) return;
    return useDecisionNavigation.subscribe(({ target }) => {
      if (target?.thread !== key) return;
      useDecisionNavigation.setState({ target: null });
      jumpToMessage(target.message);
    });
  }, [active, key, jumpToMessage]);

  useEffect(() => {
    if (
      !active ||
      thread.messages === null ||
      !initialPosition ||
      all.some(({ id }) => id === initialPosition.id)
    )
      return;
    const shouldRestore = restore.current?.id === initialPosition.id;
    if (!shouldRestore || detached) return;
    let mounted = true;
    void useBotChatStore
      .getState()
      .readAround(key, initialPosition.id)
      .then((result) => {
        if (!mounted || restore.current?.id !== initialPosition.id) return;
        const next = aroundMessage(result.messages, initialPosition.id);
        if (!next) return;
        setDetached(result);
        setPage(next);
      })
      .catch(() => {
        // An unavailable old anchor shouldn't prevent the chat from opening.
      });
    return () => {
      mounted = false;
    };
  }, [active, all, detached, initialPosition, key, thread.messages]);

  const drain = useCallback(
    (id: string) => useBotChatStore.getState().settled(key, id),
    [key],
  );

  function cancel(turn: string) {
    useBotChatStore
      .getState()
      .cancelQueued(key, turn)
      .catch((error: unknown) =>
        toast.error(turnErrorText(error, text.cancelFailed), {
          description: errorMessage(error),
        }),
      );
  }

  const retry = useCallback(
    (turn: string) => {
      useBotChatStore
        .getState()
        .retry(key, turn)
        .catch((error: unknown) =>
          toast.error(turnErrorText(error, text.retryFailed), {
            description: errorMessage(error),
          }),
        );
    },
    [key, text.retryFailed],
  );

  function sendQueued() {
    useBotChatStore
      .getState()
      .runQueue(key)
      .catch((error: unknown) =>
        toast.error(text.sendQueuedFailed, {
          description: errorMessage(error),
        }),
      );
  }

  /** Generated form replies use the same send path; failure leaves the form intact. */
  const respond = useCallback(
    async (response: string) => {
      followLatest();
      if (!(await useBotChatStore.getState().send(key, response)))
        throw new Error(text.sendFailed);
    },
    [key, followLatest, text.sendFailed],
  );

  const decide = useCallback(
    (botId: string, message: ChatMessage, approve: boolean) => {
      void useBotChatStore
        .getState()
        .decideAccess(key, botId, message.id, approve)
        .catch((error: unknown) =>
          toast.error(copy.bots.access.failed, {
            description: errorMessage(error),
          }),
        )
        .finally(() => {
          if (refreshesBotsAfter(message.request, approve))
            void useBotsStore
              .getState()
              .load()
              .catch(() => undefined);
        });
    },
    [key],
  );

  return (
    <div className="flex h-full min-h-0 flex-col">
      {requests.length > 0 && (
        <div className="flex justify-center border-b border-border/50 px-3 py-1">
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button size="sm" variant="ghost">
                {text.hiddenRequests(requests.length)}
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent
              onCloseAutoFocus={(event) => {
                if (jumpFromMenu.current) event.preventDefault();
                jumpFromMenu.current = false;
              }}
            >
              {requests.map((message, index) => (
                <DropdownMenuItem
                  key={message.id}
                  onSelect={() => jumpToMessage(message.id)}
                >
                  {text.hiddenRequest(
                    index + 1,
                    TIME.format(new Date(message.at * 1000)),
                  )}
                </DropdownMenuItem>
              ))}
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      )}
      <div
        ref={viewport}
        data-chat-viewport=""
        className="min-h-0 flex-1 overflow-y-auto [overflow-anchor:none]"
        onScroll={(event) => {
          scroll.scrolled(event.currentTarget);
          if (boundedHistory && !page && !scroll.following() && older) {
            // Don't slide the tail under somebody reading earlier messages
            // while the bot or other channel members append new ones.
            setPage({ first: all[range.start].id, last: null });
          }
        }}
      >
        <div className="flex min-h-full flex-col justify-end">
          {older && (
            <div className="flex justify-center px-3 pt-3">
              <Button
                size="sm"
                variant="ghost"
                disabled={readingHistory}
                onClick={() => loadMore("older")}
              >
                {text.olderMessages}
              </Button>
            </div>
          )}
          <div
            ref={log}
            role="log"
            aria-label={label}
            className="flex flex-col gap-5 px-6 py-6"
          >
            <MessageHistory
              messages={thread.messages === null ? null : rows}
              turns={thread.turns}
              draining={thread.draining}
              deciding={thread.deciding}
              thread={key}
              empty={empty}
              botOf={botOf}
              generative={isBot}
              wideReplies={wideReplies}
              onDrained={drain}
              onDecide={decide}
              onRetry={retry}
              onRespond={isBot && allowRespond ? respond : undefined}
            />
            {replying && !browseEarlier && (
              <Reply
                thread={key}
                bot={botOf(writer)}
                streaming={thread.streaming}
                streamKey={streamKeyOf(key, thread.streamId)}
                generative={isBot}
                wideReplies={wideReplies}
              />
            )}
            {isBot && queued.length > 0 && (
              <QueuedTurns
                turns={queued}
                canSend={!writing}
                onCancel={cancel}
                onSend={sendQueued}
              />
            )}
          </div>
          {browseEarlier && (
            <div className="flex flex-wrap justify-center gap-2 px-3 pb-3">
              {(range.end < all.length || detached?.newerCursor) && (
                <Button
                  size="sm"
                  variant="ghost"
                  disabled={readingHistory}
                  onClick={() => loadMore("newer")}
                >
                  {text.newerMessages}
                </Button>
              )}
              <Button size="sm" variant="ghost" onClick={followLatest}>
                {text.latestMessage}
              </Button>
            </div>
          )}
        </div>
      </div>
    </div>
  );
});

const NO_MESSAGES: ChatMessage[] = [];

function findHistoryRow(log: HTMLElement, id: string) {
  for (const row of log.children) {
    if (row instanceof HTMLElement && row.dataset.messageId === id) return row;
  }
}

function firstVisibleRow(view: HTMLElement, log: HTMLElement) {
  const top = view.getBoundingClientRect().top;
  for (const row of log.children) {
    if (!(row instanceof HTMLElement) || !row.dataset.messageId) continue;
    const rect = row.getBoundingClientRect();
    if (rect.bottom > top && rect.top < top + view.clientHeight)
      return { id: row.dataset.messageId, offset: rect.top - top };
  }
  return null;
}

interface MessageHistoryProps extends Pick<
  Thread,
  "messages" | "turns" | "draining" | "deciding"
> {
  thread: string;
  empty: string;
  botOf: ConversationProps["botOf"];
  generative: boolean;
  wideReplies: boolean;
  onDrained: (id: string) => void;
  onDecide: (botId: string, message: ChatMessage, approve: boolean) => void;
  onRetry: (id: string) => void;
  onRespond?: (response: string) => Promise<void>;
}

/** Streaming deltas do not remap or reparse the finished conversation. */
const MessageHistory = memo(function MessageHistory({
  messages,
  turns,
  draining,
  deciding,
  thread,
  empty,
  botOf,
  generative,
  wideReplies,
  onDrained,
  onDecide,
  onRetry,
  onRespond,
}: MessageHistoryProps) {
  if (messages === null) return null;
  if (messages.length === 0) {
    return (
      <p className="py-10 text-center text-ui text-muted-foreground">{empty}</p>
    );
  }
  const interrupted = new Set(
    turns
      .filter((turn) => turn.state === "interrupted")
      .map((turn) => turn.question.id),
  );
  return messages.map((message) => (
    <Message
      key={message.id}
      thread={thread}
      message={message}
      drainKey={
        typeof draining[message.id] === "number"
          ? streamKeyOf(thread, draining[message.id])
          : undefined
      }
      onDrained={onDrained}
      bot={botOf(message.speaker ?? null) ?? UNKNOWN_BOT}
      onDecide={onDecide}
      deciding={deciding[message.id] === true}
      interrupted={interrupted.has(message.id)}
      onRetry={onRetry}
      generative={generative}
      wideReplies={wideReplies}
      onRespond={onRespond}
    />
  ));
});

/** What the status line says while a channel answers: who is choosing, who is writing, who is next. */
function statusText(
  status: AnswerStatus,
  botOf: (speaker: string | null) => BotSummary | null,
): string {
  const channel = copy.bots.channels;
  const nameOf = (id: string) => botOf(id)?.name ?? id;
  if (status.phase === "routing") return channel.routing;
  if (status.phase !== "answering" || status.author === null) return "";
  const writing = channel.writing(nameOf(status.author));
  if (status.waiting.length === 0) return writing;
  return `${writing} · ${channel.then(status.waiting.map(nameOf).join(", "))}`;
}

/** One finished message: who wrote it, when, and the text. The bot's words are Markdown. */
const Message = memo(function Message({
  thread,
  message,
  bot,
  onDecide,
  deciding,
  interrupted,
  onRetry,
  generative,
  wideReplies,
  onRespond,
  drainKey,
  onDrained,
}: {
  thread: string;
  message: ChatMessage;
  bot: BotSummary;
  onDecide: (botId: string, message: ChatMessage, approve: boolean) => void;
  /** This request's decision is on its way: its buttons wait. */
  deciding: boolean;
  /** The answer to this message was cut short: it says so, and offers to ask again. */
  interrupted: boolean;
  onRetry: (id: string) => void;
  /** A 1:1 bot's reply, whose `lynx-ui` blocks are drawn. A channel keeps plain Markdown. */
  generative: boolean;
  /** Let this reply's Markdown use the whole column; widgets keep their own limits. */
  wideReplies: boolean;
  /** Absent when the box is blocked: the drawn UI shows, but cannot answer. */
  onRespond?: (response: string) => Promise<void>;
  /** Set while this saved reply still draws its text: the stream it was written in. */
  drainKey?: string;
  onDrained: (id: string) => void;
}) {
  const text = copy.bots.chat;
  if (message.private)
    return (
      <div data-message-id={message.id} tabIndex={-1} className="grid">
        <PrivateMarker over={thread} bot={bot.id} {...message.private} />
      </div>
    );
  if (message.author === "error") {
    return (
      <div data-message-id={message.id} tabIndex={-1} className="pl-9">
        <BotRunActivity thread={thread} replyId={message.id} />
        <p role="alert" className="text-meta text-destructive">
          {text.failed}: {message.text}
        </p>
      </div>
    );
  }
  const mine = message.author === "user";
  // A trigger's admitted turn ID is its immutable automated thread suffix, not a
  // marker the user or an external message could add to ordinary message text.
  const trigger = mine && thread.endsWith(`:auto-${message.id}`);
  const author = trigger
    ? triggerCopy.messageAuthor
    : mine
      ? text.you
      : bot.name;
  const when = new Date(message.at * 1000);
  return (
    <article
      data-message-id={message.id}
      tabIndex={-1}
      className="group flex items-start gap-3"
    >
      {mine ? (
        <span
          aria-hidden="true"
          className="inline-flex size-6 shrink-0 items-center justify-center rounded-md bg-muted text-meta font-medium text-foreground"
        >
          {author.charAt(0)}
        </span>
      ) : (
        <BotAvatar name={bot.name} seed={bot.id} color={bot.color} />
      )}
      <div className="min-w-0 flex-1">
        <div className="flex items-baseline gap-2">
          <span className="text-ui font-medium">{author}</span>
          <time
            dateTime={when.toISOString()}
            className="text-meta text-muted-foreground tabular-nums"
          >
            {TIME.format(when)}
          </time>
          {!message.request && message.text !== "" && (
            <CopyButton
              text={message.text}
              label={text.copyMessage}
              className="ml-auto"
            />
          )}
          {generative &&
            !mine &&
            !message.request &&
            !message.stopped &&
            !interrupted &&
            drainKey === undefined &&
            message.text.trim() && (
              <SaveBotReport
                botId={bot.id}
                thread={thread}
                message={message.id}
              />
            )}
        </div>
        {!mine && !message.request && (
          <BotRunActivity thread={thread} replyId={message.id} />
        )}
        <div className="mt-0.5 text-ui break-words">
          {trigger ? (
            <div className="rounded-md bg-sidebar-accent/35">
              <TriggerDisclosure title={triggerCopy.messageDetails}>
                <p className="whitespace-pre-wrap break-words text-meta text-muted-foreground">
                  {message.text}
                </p>
              </TriggerDisclosure>
            </div>
          ) : mine ? (
            <p className="whitespace-pre-wrap">{message.text}</p>
          ) : message.request ? (
            <AccessRequestCard
              request={message.request}
              reason={message.text}
              busy={deciding}
              onDecide={(approve) => onDecide(bot.id, message, approve)}
            />
          ) : message.stopped && message.text === "" ? (
            <p className="text-meta text-muted-foreground">
              {text.stoppedBeforeAnswer}
            </p>
          ) : (
            // Only a finished reply draws its UI; a stopped or interrupted one shows a notice instead.
            <Paced
              target={message.text}
              streamKey={drainKey ?? ""}
              paced={drainKey !== undefined}
              atomic={generative}
              onDrained={() => onDrained(message.id)}
            >
              {(visible) =>
                generative ? (
                  <BotReplyContent
                    text={visible}
                    state={
                      drainKey !== undefined
                        ? "streaming"
                        : interrupted || message.stopped
                          ? "cut"
                          : "complete"
                    }
                    wideReplies={wideReplies}
                    onRespond={onRespond}
                  />
                ) : (
                  <ChatMarkdown wideReplies={wideReplies}>
                    {visible}
                  </ChatMarkdown>
                )
              }
            </Paced>
          )}
          {message.image && (
            <BotMessageImage thread={thread} image={message.image} />
          )}
          {message.stopped && message.text !== "" && (
            <p className="mt-1 text-meta text-muted-foreground">
              {text.stopped}
            </p>
          )}
          {interrupted && (
            <InterruptedNotice onRetry={() => onRetry(message.id)} />
          )}
        </div>
      </div>
    </article>
  );
});

interface PaceProps {
  target: string;
  streamKey: string;
  paced: boolean;
  /** A generated reply: its `lynx-ui` blocks are single steps, not letters. */
  atomic: boolean;
  onDrained?: () => void;
  children: (visible: string) => ReactNode;
}

/** Finished history has no animation hook or per-message motion listener. */
function Paced({ paced, ...props }: PaceProps) {
  if (!paced) return <>{props.children(props.target)}</>;
  return <ActivePace {...props} />;
}

/** Only an in-progress reply needs a growing prefix and a drain callback. */
function ActivePace({
  target,
  streamKey,
  atomic,
  onDrained,
  children,
}: Omit<PaceProps, "paced">) {
  const spans = useMemo(
    () => (atomic ? atomicSpans(target) : NO_SPANS),
    [atomic, target],
  );
  const visible = usePacedText(target, streamKey, {
    paced: true,
    spans,
    onDrained,
  });
  return <>{children(visible)}</>;
}

const NO_SPANS: AtomicSpan[] = [];

/**
 * The reply while it is being written: the bot's name, then the text so far. Until the first piece
 * arrives, the working status stands in for it.
 */
function Reply({
  thread,
  bot,
  streaming,
  streamKey,
  generative,
  wideReplies,
}: {
  thread: string;
  bot: BotSummary | null;
  streaming: string;
  /** Names the stream: a reply that finishes keeps the same key, so its text carries on. */
  streamKey: string;
  generative: boolean;
  /** Let the streaming reply's Markdown use the whole column, as its saved form will. */
  wideReplies: boolean;
}) {
  const text = copy.bots.chat;
  const hasActivity = useBotActivityStore(
    (state) => (state[thread] ?? noActivity).running !== null,
  );
  return (
    <article className="flex items-start gap-3" aria-busy="true">
      {bot && (
        <BotAvatar
          name={bot.name}
          seed={bot.id}
          color={bot.color}
          situation={hasActivity ? "tool" : "thinking"}
        />
      )}
      <div className={bot ? "min-w-0 flex-1" : "min-w-0 flex-1 pl-9"}>
        {bot && <div className="text-ui font-medium">{bot.name}</div>}
        <BotRunActivity thread={thread} live />
        {streaming ? (
          <div className="mt-0.5 text-ui break-words">
            <Paced
              key={streamKey}
              target={streaming}
              streamKey={streamKey}
              paced
              atomic={generative}
            >
              {(visible) =>
                generative ? (
                  <BotReplyContent
                    text={visible}
                    state="streaming"
                    wideReplies={wideReplies}
                  />
                ) : (
                  <ChatMarkdown wideReplies={wideReplies}>
                    {visible}
                  </ChatMarkdown>
                )
              }
            </Paced>
          </div>
        ) : !hasActivity ? (
          <span
            role="status"
            className="mt-1 inline-flex items-center gap-2 rounded-md bg-muted px-3 py-1 text-meta text-muted-foreground"
          >
            {text.working}
            <ThinkingDots />
          </span>
        ) : null}
      </div>
    </article>
  );
}

/** Three dots that pulse one after another; still when the system asks for less motion. */
function ThinkingDots() {
  return (
    <span aria-hidden="true" className="inline-flex gap-0.5">
      {[0, 1, 2].map((dot) => (
        <span
          key={dot}
          className="size-1 animate-pulse rounded-full bg-current motion-reduce:animate-none"
          style={{ animationDelay: `${dot * 150}ms` }}
        />
      ))}
    </span>
  );
}
