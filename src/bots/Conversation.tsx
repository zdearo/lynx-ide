import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { toast } from "sonner";

import type { BotSummary, ChatMessage } from "@/bindings";
import { refreshesBotsAfter } from "@/bots/access-request-model";
import { useBotsStore } from "@/bots/bots-store";
import { CopyButton } from "@/bots/CopyButton";
import { AccessRequestCard } from "@/bots/AccessRequestCard";
import { BotAvatar } from "@/bots/BotAvatar";
import { ChatMarkdown } from "@/bots/BotMarkdown";
import { BotReplyContent } from "@/bots/generated-ui/BotReplyContent";
import { atomicSpans, type AtomicSpan } from "@/bots/generated-ui/reply-blocks";
import {
  isWriting,
  streamKeyOf,
  queuedOf,
  threadOf,
  turnStateOf,
  useBotChatStore,
  type AnswerStatus,
} from "@/bots/bot-chat-store";
import { InterruptedNotice, QueuedTurns } from "@/bots/TurnNotices";
import { turnErrorText } from "@/bots/turn-errors";
import { usePacedText } from "@/bots/use-streamed-text";
import { ArrowUpIcon, StopIcon } from "@phosphor-icons/react";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { errorMessage } from "@/lib/error-message";
import { copy } from "@/ui-copy";

/** How close to the bottom, in pixels, still counts as reading the newest messages. */
const AT_BOTTOM_PX = 32;

const TIME = new Intl.DateTimeFormat(undefined, {
  hour: "2-digit",
  minute: "2-digit",
});

/** Stands in for a speaker the sidebar no longer lists, so its messages still read. */
const UNKNOWN_BOT: BotSummary = {
  id: "",
  name: copy.bots.chat.bot,
  color: "graphite",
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
  /**
   * Let bot replies use the full message column. Only the Bots view's own chat turns this on; channels
   * and chats embedded in Team cards keep the default prose measure.
   */
  wideReplies?: boolean;
}

/**
 * A conversation across the main area: what was said, the reply being written, and the box to write
 * in. The newest message sits just above the box, and older ones scroll up.
 */
export function Conversation({
  thread: key,
  label,
  placeholder,
  empty,
  loadFailed,
  botOf,
  blocked,
  approvals,
  wideReplies = false,
}: ConversationProps) {
  const thread = useBotChatStore((state) => threadOf(state, key));
  const load = useBotChatStore((state) => state.load);
  const send = useBotChatStore((state) => state.send);
  const decideAccess = useBotChatStore((state) => state.decideAccess);
  const stop = useBotChatStore((state) => state.stop);
  const stopAndSend = useBotChatStore((state) => state.stopAndSend);
  const settled = useBotChatStore((state) => state.settled);
  const cancelQueued = useBotChatStore((state) => state.cancelQueued);
  const retry = useBotChatStore((state) => state.retry);
  const runQueue = useBotChatStore((state) => state.runQueue);
  const [draft, setDraft] = useState("");
  const endRef = useRef<HTMLDivElement>(null);
  const logRef = useRef<HTMLDivElement>(null);
  // Whether the view sits at the bottom. A reply follows only then, so older messages are not pulled away.
  const followRef = useRef(true);
  const text = copy.bots.chat;
  const messages = thread.messages ?? [];
  const status = thread.status;
  // The member writing the reply in progress. A channel that is still choosing has none yet.
  const writer = thread.streamingAuthor ?? status?.author ?? null;
  const replying =
    thread.thinking &&
    (status === null ||
      status.phase === "answering" ||
      thread.streaming !== "");
  const statusLine = thread.thinking && status ? statusText(status, botOf) : "";
  // A bot's chat queues what is sent while it answers; a channel answers one message at a time.
  const isBot = key.startsWith("bot:");
  const writing = isWriting(thread);
  const queued = queuedOf(thread);

  useEffect(() => {
    load(key).catch((error: unknown) =>
      toast.error(loadFailed, { description: errorMessage(error) }),
    );
  }, [key, load, loadFailed]);

  // The visible text grows between provider events. Follow the content's actual height.
  useEffect(() => {
    const log = logRef.current;
    if (!log) return;
    const observer = new ResizeObserver(() => {
      if (followRef.current) endRef.current?.scrollIntoView({ block: "end" });
    });
    observer.observe(log);
    return () => observer.disconnect();
  }, []);

  // A channel shows its reply row only once a member is answering, so the row's appearance counts too.
  useEffect(() => {
    if (followRef.current) endRef.current?.scrollIntoView({ block: "end" });
  }, [messages.length, replying, thread.streaming.length]);

  function submit() {
    const message = draft.trim();
    if (!message || blocked || (thread.thinking && !isBot)) return;
    // Sending shows the new message, even when the view had been scrolled up.
    followRef.current = true;
    setDraft("");
    void send(key, message);
  }

  function stopAnswer() {
    stop(key).catch((error: unknown) =>
      toast.error(text.stopFailed, { description: errorMessage(error) }),
    );
  }

  /** Parar e enviar: the answer being written stops, and the draft is sent behind the queue, or now. */
  function stopAndSendDraft() {
    const message = draft.trim();
    if (!message || blocked) return;
    followRef.current = true;
    setDraft("");
    void stopAndSend(key, message);
  }

  function cancel(turn: string) {
    cancelQueued(key, turn).catch((error: unknown) =>
      toast.error(turnErrorText(error, text.cancelFailed), {
        description: errorMessage(error),
      }),
    );
  }

  function retryTurn(turn: string) {
    retry(key, turn).catch((error: unknown) =>
      toast.error(turnErrorText(error, text.retryFailed), {
        description: errorMessage(error),
      }),
    );
  }

  function sendQueued() {
    runQueue(key).catch((error: unknown) =>
      toast.error(text.sendQueuedFailed, { description: errorMessage(error) }),
    );
  }

  /**
   * A reply the person picked in a generated UI: it goes through the same send as the box, in this
   * conversation. A failure rejects, so the form keeps what the person chose.
   */
  async function respond(response: string): Promise<void> {
    followRef.current = true;
    if (!(await send(key, response))) throw new Error(text.sendFailed);
  }

  function decide(bot: string, messageId: string, approve: boolean) {
    const request = messages.find(
      (message) => message.id === messageId,
    )?.request;
    void decideAccess(key, bot, messageId, approve)
      .catch((error: unknown) =>
        toast.error(copy.bots.access.failed, {
          description: errorMessage(error),
        }),
      )
      // A bot created by an approval is listed even when the conversation could not be read again.
      .finally(() => {
        if (refreshesBotsAfter(request, approve))
          void useBotsStore
            .getState()
            .load()
            .catch(() => undefined);
      });
  }

  function onKeyDown(event: KeyboardEvent<HTMLTextAreaElement>) {
    // Enter sends; Shift+Enter starts a new line, and Enter during an IME composition is not a send.
    if (
      event.key === "Enter" &&
      !event.shiftKey &&
      !event.nativeEvent.isComposing
    ) {
      event.preventDefault();
      submit();
    }
  }

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div
        className="min-h-0 flex-1 overflow-y-auto"
        onScroll={(event) => {
          const { scrollTop, scrollHeight, clientHeight } = event.currentTarget;
          followRef.current =
            scrollHeight - scrollTop - clientHeight < AT_BOTTOM_PX;
        }}
      >
        <div className="flex min-h-full flex-col justify-end">
          <div
            ref={logRef}
            role="log"
            aria-label={label}
            className="flex flex-col gap-5 px-6 py-6"
          >
            {thread.messages !== null && messages.length === 0 && (
              <p className="py-10 text-center text-ui text-muted-foreground">
                {empty}
              </p>
            )}
            {messages.map((message) => {
              const bot = botOf(message.speaker ?? null) ?? UNKNOWN_BOT;
              const drained = thread.draining[message.id];
              return (
                <Message
                  key={message.id}
                  message={message}
                  drainKey={
                    typeof drained === "number"
                      ? streamKeyOf(key, drained)
                      : undefined
                  }
                  onDrained={() => settled(key, message.id)}
                  bot={bot}
                  onDecide={(messageId, approve) =>
                    decide(bot.id, messageId, approve)
                  }
                  deciding={thread.deciding[message.id] === true}
                  interrupted={
                    turnStateOf(thread, message.id) === "interrupted"
                  }
                  onRetry={() => retryTurn(message.id)}
                  generative={isBot}
                  wideReplies={wideReplies}
                  onRespond={
                    isBot && blocked === undefined ? respond : undefined
                  }
                />
              );
            })}
            {replying && (
              <Reply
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
        </div>
        <div ref={endRef} />
      </div>

      {approvals}

      <div
        role="status"
        aria-live="polite"
        className="min-h-5 px-6 text-meta text-muted-foreground"
      >
        {statusLine}
      </div>

      <form
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
        className="px-6 pt-2 pb-4"
      >
        <div className="flex items-end gap-2 rounded-lg border border-input bg-muted/40 p-2 focus-within:ring-2 focus-within:ring-ring">
          <Textarea
            value={draft}
            rows={1}
            aria-label={placeholder}
            placeholder={blocked ?? placeholder}
            disabled={blocked !== undefined}
            onChange={(event) => setDraft(event.target.value)}
            onKeyDown={onKeyDown}
            className="max-h-40 min-h-8 flex-1 resize-none border-0 bg-transparent px-2 py-1.5 shadow-none focus-visible:ring-0 dark:bg-transparent"
          />
          {writing && (
            <TooltipIconButton
              label={text.stop}
              variant="default"
              size="icon-sm"
              className="rounded-full"
              onClick={stopAnswer}
            >
              <StopIcon />
            </TooltipIconButton>
          )}
          {writing && isBot && draft.trim() !== "" && (
            <Button size="sm" variant="outline" onClick={stopAndSendDraft}>
              {text.stopAndSend}
            </Button>
          )}
          <TooltipIconButton
            label={text.send}
            variant="default"
            size="icon-sm"
            className="rounded-full"
            disabled={
              !draft.trim() || blocked !== undefined || (writing && !isBot)
            }
            onClick={submit}
          >
            <ArrowUpIcon />
          </TooltipIconButton>
        </div>
      </form>
    </div>
  );
}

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
function Message({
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
  message: ChatMessage;
  bot: BotSummary;
  onDecide: (messageId: string, approve: boolean) => void;
  /** This request's decision is on its way: its buttons wait. */
  deciding: boolean;
  /** The answer to this message was cut short: it says so, and offers to ask again. */
  interrupted: boolean;
  onRetry: () => void;
  /** A 1:1 bot's reply, whose `lynx-ui` blocks are drawn. A channel keeps plain Markdown. */
  generative: boolean;
  /** Let this reply's Markdown use the whole column; widgets keep their own limits. */
  wideReplies: boolean;
  /** Absent when the box is blocked: the drawn UI shows, but cannot answer. */
  onRespond?: (response: string) => Promise<void>;
  /** Set while this saved reply still draws its text: the stream it was written in. */
  drainKey?: string;
  onDrained: () => void;
}) {
  const text = copy.bots.chat;
  if (message.author === "error") {
    return (
      <p role="alert" className="pl-9 text-meta text-destructive">
        {text.failed}: {message.text}
      </p>
    );
  }
  const mine = message.author === "user";
  const when = new Date(message.at * 1000);
  return (
    <article className="group flex items-start gap-3">
      {mine ? (
        <span
          aria-hidden="true"
          className="inline-flex size-6 shrink-0 items-center justify-center rounded-md bg-muted text-meta font-medium text-foreground"
        >
          {text.you.charAt(0)}
        </span>
      ) : (
        <BotAvatar name={bot.name} seed={bot.id} color={bot.color} />
      )}
      <div className="min-w-0 flex-1">
        <div className="flex items-baseline gap-2">
          <span className="text-ui font-medium">
            {mine ? text.you : bot.name}
          </span>
          <time
            dateTime={when.toISOString()}
            className="text-meta text-muted-foreground tabular-nums"
          >
            {TIME.format(when)}
          </time>
          {!message.request && (
            <CopyButton
              text={message.text}
              label={text.copyMessage}
              className="ml-auto"
            />
          )}
        </div>
        <div className="mt-0.5 text-ui break-words">
          {mine ? (
            <p className="whitespace-pre-wrap">{message.text}</p>
          ) : message.request ? (
            <AccessRequestCard
              request={message.request}
              reason={message.text}
              busy={deciding}
              onDecide={(approve) => onDecide(message.id, approve)}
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
              onDrained={onDrained}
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
          {message.stopped && message.text !== "" && (
            <p className="mt-1 text-meta text-muted-foreground">
              {text.stopped}
            </p>
          )}
          {interrupted && <InterruptedNotice onRetry={onRetry} />}
        </div>
      </div>
    </article>
  );
}

/** Draws `target` letter by letter while `paced`; `children` gets the text shown so far. */
function Paced({
  target,
  streamKey,
  paced,
  atomic,
  onDrained,
  children,
}: {
  target: string;
  streamKey: string;
  paced: boolean;
  /** A generated reply: its `lynx-ui` blocks are single steps, not letters. */
  atomic: boolean;
  onDrained?: () => void;
  children: (visible: string) => ReactNode;
}) {
  const spans = useMemo(
    () => (atomic ? atomicSpans(target) : NO_SPANS),
    [atomic, target],
  );
  const visible = usePacedText(target, streamKey, {
    paced,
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
  bot,
  streaming,
  streamKey,
  generative,
  wideReplies,
}: {
  bot: BotSummary | null;
  streaming: string;
  /** Names the stream: a reply that finishes keeps the same key, so its text carries on. */
  streamKey: string;
  generative: boolean;
  /** Let the streaming reply's Markdown use the whole column, as its saved form will. */
  wideReplies: boolean;
}) {
  const text = copy.bots.chat;
  return (
    <article className="flex items-start gap-3" aria-busy="true">
      {bot && <BotAvatar name={bot.name} seed={bot.id} color={bot.color} />}
      <div className={bot ? "min-w-0 flex-1" : "min-w-0 flex-1 pl-9"}>
        {bot && <div className="text-ui font-medium">{bot.name}</div>}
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
        ) : (
          <span
            role="status"
            className="mt-1 inline-flex items-center gap-2 rounded-md border border-border bg-muted px-3 py-1 text-meta text-muted-foreground"
          >
            {text.working}
            <ThinkingDots />
          </span>
        )}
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
