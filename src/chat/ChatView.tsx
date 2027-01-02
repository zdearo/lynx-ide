import { commands, type PromptImage } from "@/bindings";
import { unwrap } from "@/lib/ipc-result";
import {
  imageUrl,
  isImage,
  MAX_IMAGES,
  toPromptImage,
} from "@/chat/prompt-images";
import { ChatImage, WorktreeImage } from "@/chat/ChatImage";
import { mention, mentionAt } from "@/chat/mentions";
import { QuestionCard } from "@/chat/QuestionCard";
import { XIcon } from "@/components/icons/line-icons";
import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useCallback,
  memo,
  type ReactNode,
} from "react";
import {
  ArrowUpIcon,
  CircleNotchIcon,
  PaperPlaneRightIcon,
  PlusIcon,
  StopIcon,
  PencilSimpleIcon,
} from "@phosphor-icons/react";

import { botDrafts } from "@/bots/bot-draft-store";
import { ChatMarkdown } from "@/bots/BotMarkdown";
import { CopyButton } from "@/bots/CopyButton";
import { BotReplyContent } from "@/bots/generated-ui/BotReplyContent";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";
import { machineCopy } from "@/ui-copy/machines";
import { isSshWorktreeKey } from "@/remote/worktree-key";

import { LynxMark } from "./LynxMark";
import { ModelPicker, QUIET_TRIGGER } from "./ModelPicker";
import { PermissionCard } from "./PermissionCard";
import { CHAT_AGENTS, chatKey, toChatAgent, useChatStore } from "./chat-store";
import { RecentSessions } from "./RecentSessions";
import { SessionPlace } from "./SessionPlace";
import { MachineStrip } from "./MachineStrip";
import { sameRow } from "./chat-window";
import { useEarlierTurns } from "./use-earlier-turns";
import { useNow } from "./use-now";
import { useSteadyScroll } from "./use-steady-scroll";
import { ENTER } from "./Reveal";
import { Steps } from "./Steps";
import { WorkersBlock, WorkersRunning } from "./WorkersBlock";
import { ChangedFiles } from "./ChangedFiles";
import { PrivateMarker } from "./PrivateMarker";
import {
  shownRows,
  isPrivateNote,
  emptyTranscript,
  retryable,
  tokensPerSecond,
  workedFor,
  type ChatRow,
} from "./chat-transcript";

/** A conversation with a bot, which lives in no worktree and brings its own agent and model. */
export interface BotPlace {
  chat: string;
  name: string;
  /** Its avatar, over the empty conversation. */
  mark: ReactNode;
  /** What waits for the person outside the transcript, above the composer. */
  extra?: ReactNode;
  /** In a channel, who each of its bots is. A channel takes words only. */
  voice?: (
    bot: string,
    speaking?: boolean,
  ) => { name: string; mark: ReactNode };
  /** Two bots' private conversation: the person reads it and answers what it asks them. */
  readOnly?: boolean;
}

export function ChatView({
  worktree = "",
  bot,
}: {
  worktree?: string;
  bot?: BotPlace;
}) {
  const chat = useChatStore((state) => bot?.chat ?? chatKey(state, worktree));
  const draft = useChatStore((state) => !bot && !state.current[worktree]);
  const transcript = useChatStore(
    (state) => state.transcripts[chat] ?? emptyTranscript,
  );
  const { items, busy } = transcript;
  const readOnly = bot?.readOnly;
  const again = bot && !readOnly && retryable(transcript);
  const history = useChatStore((state) => state.history[chat]);
  // A conversation still being read is not a new one.
  // A bot's is being read until it says otherwise.
  const empty =
    items.length === 0 &&
    (bot ? history?.loading === false : !history?.loading);
  const shown = shownRows(items);
  // Only the two bots write there, and each message already has its author over it.
  const rows = readOnly
    ? shown.filter((row) => row.kind !== "user" && row.kind !== "turn")
    : shown;
  // Who is writing in a channel: the last one to take the turn.
  const speaking = rows.map((row) => row.kind).lastIndexOf("speaker");
  const { log, content, onScroll } = useSteadyScroll(chat, items);
  const { first, more, above } = useEarlierTurns(chat, rows, log);

  // Both lists are asked for up front, so switching agents does not wait.
  useEffect(() => {
    void useChatStore.getState().loadModels("opencode", worktree);
    void useChatStore.getState().loadModels("claude", worktree);
    void useChatStore.getState().loadModels("codex", worktree);
  }, [worktree]);

  return (
    <section
      aria-label={copy.chat.title}
      // An empty conversation puts the composer in the middle, under the mark.
      className={cn("flex h-full min-h-0 flex-col", empty && "justify-center")}
    >
      {empty && bot && (
        <div className="grid justify-items-center gap-2 pb-6">
          {bot.mark}
          <h2 className="text-ui font-medium">{bot.name}</h2>
        </div>
      )}
      {empty && !bot && (
        <LynxMark>
          <h2 className="sr-only">{copy.chat.emptyTitle}</h2>
        </LynxMark>
      )}
      <div
        ref={log}
        role="log"
        aria-label={copy.chat.title}
        tabIndex={0}
        onScroll={onScroll}
        className={cn(
          "min-h-0 flex-1 overflow-y-auto [overflow-anchor:none]",
          empty && "hidden",
        )}
      >
        {above && <div ref={more} aria-hidden />}
        <div
          ref={content}
          // Rows keep their height when the box is held taller than them.
          className="mx-auto grid max-w-4xl grid-cols-1 content-start gap-3 px-4 py-3 text-ui"
        >
          {rows.slice(first).map((item, index) => (
            // Keyed by its place in the whole conversation, so rows above do not renumber it.
            <Row
              key={first + index - (history?.rowsAbove ?? 0)}
              item={item}
              live={
                busy &&
                (first + index === rows.length - 1 ||
                  first + index === speaking)
              }
              chat={chat}
              worktree={worktree}
              botName={bot?.name}
              voice={bot?.voice}
              readOnly={readOnly}
            />
          ))}
          {again && (
            <Button
              size="sm"
              variant="outline"
              className="justify-self-start"
              onClick={() =>
                void useChatStore
                  .getState()
                  .sendTo(chat, again.text, again.images)
              }
            >
              {copy.bots.chat.tryAgain}
            </Button>
          )}
          {/* The turn line ticks every second, so only this is announced. */}
          <p role="status" className="sr-only">
            {busy ? copy.chat.working : ""}
          </p>
        </div>
      </div>
      {isSshWorktreeKey(worktree) && (
        <MachineStrip key={worktree} worktree={worktree} />
      )}
      {!bot && <WorkersRunning chat={chat} />}
      {/* A bot says it in one line, without the commands behind it. */}
      {!bot && <BackgroundRunning chat={chat} />}
      {bot?.extra}
      {/* One draft field, so what is typed survives picking where to run it. */}
      {!readOnly && (
        <Composer
          key={draft ? "draft" : chat}
          chat={chat}
          worktree={worktree}
          busy={busy}
          botName={bot?.name}
          channel={bot?.voice !== undefined}
        />
      )}
      {/* Room below keeps the composer above the middle, where the eye goes. */}
      {empty && !bot && <SessionPlace worktree={worktree} />}
      {/* Its own height, so the composer does not move with what is listed. */}
      {empty && !bot && (
        <div className="h-[max(20vh,12rem)] shrink-0 overflow-y-auto">
          <RecentSessions worktree={worktree} />
        </div>
      )}
    </section>
  );
}

const Row = memo(
  function Row({
    item,
    live,
    chat,
    worktree,
    botName,
    voice,
    readOnly,
  }: {
    readOnly?: boolean;
    item: ChatRow;
    live: boolean;
    chat: string;
    worktree: string;
    botName?: string;
    voice?: BotPlace["voice"];
  }) {
    const plain = botName !== undefined;
    // A bot changes nothing itself, and the diffs would open in no worktree.
    if (plain && item.kind === "changes") return null;
    // Nor does it show what it thought.
    const steps =
      item.kind === "steps" && plain
        ? item.steps.filter((step) => step.kind === "tool")
        : item.kind === "steps"
          ? item.steps
          : [];
    if (item.kind === "steps" && steps.length === 0) return null;
    return (
      <div className={cn("min-w-0 grid grid-cols-1", ENTER)}>
        {item.kind === "steps" ? (
          <Steps steps={steps} live={live} plain={plain} />
        ) : (
          <Item
            item={item}
            chat={chat}
            worktree={worktree}
            botName={botName}
            voice={voice}
            readOnly={readOnly}
            live={live}
          />
        )}
      </div>
    );
  },
  (a, b) =>
    a.live === b.live &&
    a.chat === b.chat &&
    a.worktree === b.worktree &&
    a.botName === b.botName &&
    a.voice === b.voice &&
    a.readOnly === b.readOnly &&
    sameRow(a.item, b.item),
);

/** What the agent left running, which may outlast its answer. */
function BackgroundRunning({ chat }: { chat: string }) {
  const tasks = useChatStore((state) => state.transcripts[chat]?.background);
  if (!tasks?.length) return null;
  return (
    <p
      title={tasks.join("\n")}
      className="mx-auto flex h-7 max-w-4xl min-w-0 shrink-0 items-center gap-2 px-4 text-meta text-muted-foreground"
    >
      <CircleNotchIcon
        aria-hidden
        className="size-4 shrink-0 animate-spin motion-reduce:animate-none"
      />
      <span className="shrink-0">{copy.chat.background(tasks.length)}</span>
      <span className="truncate font-mono">{tasks.join(", ")}</span>
    </p>
  );
}

/** How fast the answer is being written, or the last one was. */
function Speed({ chat }: { chat: string }) {
  const speed = useChatStore((state) =>
    tokensPerSecond(state.transcripts[chat]?.stream),
  );
  if (speed === null) return null;
  return (
    <span
      title={copy.chat.speedHint}
      className="px-1 text-meta text-muted-foreground tabular-nums"
    >
      {copy.chat.speed(speed)}
    </span>
  );
}

/** The reply, with the images it names read from the worktree. */
function Reply({ text, worktree }: { text: string; worktree: string }) {
  const read = useCallback(
    ({ src, alt }: { src?: string | Blob; alt?: string }) => (
      <WorktreeImage
        worktree={worktree}
        source={typeof src === "string" ? src : ""}
        alt={alt ?? ""}
      />
    ),
    [worktree],
  );
  return (
    // Outside a worktree there is nowhere to read a named image from.
    <ChatMarkdown wideReplies image={worktree ? read : undefined}>
      {text}
    </ChatMarkdown>
  );
}

function Item({
  item,
  chat,
  worktree,
  botName,
  voice,
  live,
  readOnly,
}: {
  readOnly?: boolean;
  voice?: BotPlace["voice"];
  live: boolean;
  item: Exclude<ChatRow, { kind: "steps" }>;
  chat: string;
  worktree: string;
  botName?: string;
}) {
  switch (item.kind) {
    case "user":
      return (
        <div className="group relative grid max-w-full min-w-0 grid-cols-1 gap-2 justify-self-end rounded-lg bg-card px-3 py-2 break-words whitespace-pre-wrap">
          <span className="sr-only">{copy.chat.you}: </span>
          {item.images && (
            <span className="flex flex-wrap justify-end gap-2">
              {item.images.map((image, index) => (
                <ChatImage
                  key={index}
                  src={imageUrl(image)}
                  alt={copy.chat.attached(index + 1)}
                />
              ))}
            </span>
          )}
          {item.text}
          {botName !== undefined && item.text && (
            <CopyButton
              text={item.text}
              label={copy.bots.chat.copyMessage}
              className="absolute top-1 -left-8"
            />
          )}
        </div>
      );
    case "assistant":
      return (
        <div className="min-w-0 break-words">
          {/* In a channel the line above names who speaks. */}
          {!voice && (
            <span className="sr-only">{botName ?? copy.chat.agent}: </span>
          )}
          {botName === undefined ? (
            <Reply text={item.text} worktree={worktree} />
          ) : (
            <div className="group grid min-w-0 grid-cols-1">
              <BotReplyContent
                pieces
                wideReplies
                text={item.text}
                state={live ? "streaming" : "complete"}
                onRespond={
                  live || readOnly
                    ? undefined
                    : (answer) => useChatStore.getState().sendTo(chat, answer)
                }
              />
              {!live && (
                <CopyButton
                  text={item.text}
                  label={copy.bots.chat.copyMessage}
                  className="justify-self-end"
                />
              )}
            </div>
          )}
        </div>
      );
    case "private":
      return (
        <PrivateMarker
          over={chat}
          bot={item.bot}
          peer={item.peer}
          sent={item.sent}
        />
      );
    case "speaker": {
      const speaker = voice?.(item.bot, live);
      return speaker ? (
        <p className="flex items-center gap-2 text-ui font-medium">
          {speaker.mark}
          {speaker.name}
        </p>
      ) : null;
    }
    case "turn":
      return <Turn {...item} steps={botName === undefined ? item.steps : 0} />;
    case "permission":
      return (
        <PermissionCard chat={chat} item={item} plain={botName !== undefined} />
      );
    case "question":
      return <QuestionCard chat={chat} item={item} />;
    case "workers":
      return (
        <WorkersBlock sessions={item.sessions} plain={botName !== undefined} />
      );
    case "changes":
      return <ChangedFiles files={item.files} worktree={worktree} />;
    case "error":
      return (
        <p role="alert" className="text-destructive">
          {copy.chat.failed}: {item.text}
        </p>
      );
    case "notice":
      return <p className="text-muted-foreground">{copy.chat.closed}</p>;
  }
}

/** How long the answer has been at it, and in how many steps. */
function Turn({
  startedAt,
  endedAt,
  steps,
}: {
  startedAt: number;
  endedAt?: number;
  steps: number;
}) {
  const now = useNow(endedAt === undefined);
  return (
    <p className="flex items-center gap-1.5 text-nested text-muted-foreground">
      {endedAt === undefined && (
        <CircleNotchIcon
          aria-hidden
          className="size-3.5 animate-spin text-agent motion-reduce:animate-none"
        />
      )}
      {copy.chat.workedFor(workedFor((endedAt ?? now) - startedAt))}
      {steps > 0 && (
        <>
          <span aria-hidden>·</span>
          {copy.chat.steps(steps)}
        </>
      )}
    </p>
  );
}

const Composer = memo(function Composer({
  chat,
  worktree,
  busy,
  botName,
  channel,
}: {
  chat: string;
  worktree: string;
  busy: boolean;
  botName?: string;
  channel?: boolean;
}) {
  // A bot keeps what was being typed in each thread.
  const [text, setText] = useState(() =>
    botName === undefined ? "" : botDrafts.read(chat),
  );
  useEffect(() => {
    if (botName !== undefined) botDrafts.write(chat, text);
  }, [botName, chat, text]);
  const field = useRef<HTMLTextAreaElement>(null);
  // Grows with what is typed, up to its max height; measured, as WebKitGTK lacks `field-sizing`.
  useLayoutEffect(() => {
    const element = field.current;
    if (!element) return;
    const before = element.style.height;
    element.style.transition = "none";
    element.style.height = "auto";
    const borders = element.offsetHeight - element.clientHeight;
    const after = `${element.scrollHeight + borders}px`;
    element.style.height = before;
    // Read back, so the next height is a change the transition sees.
    void element.offsetHeight;
    element.style.transition = "";
    element.style.height = after;
    // Only past the limit: while the height is still gliding, a bar would flash.
    const limit = parseFloat(getComputedStyle(element).maxHeight);
    element.style.overflowY = parseFloat(after) > limit ? "auto" : "hidden";
  }, [text]);
  const agent = useChatStore((state) => state.agents[chat] ?? "opencode");
  // On a host, Stop reaches the workers too, so it stays while they run.
  const hostWorking = useChatStore(
    (state) =>
      (chat.startsWith("bot:") || chat.startsWith("channel:")) &&
      chat.includes("@") &&
      !!state.transcripts[chat]?.background?.length,
  );
  // A conversation keeps its agent: another one would not know what was said.
  const started = useChatStore(
    (state) =>
      (state.transcripts[chat]?.items.length ?? 0) > 0 ||
      !!state.history[chat]?.loading,
  );
  const queued = useChatStore((state) => state.queue[chat]);
  const waiting = queued?.filter((message) => !isPrivateNote(message.text));
  const pending = useChatStore((state) => state.pending[chat]);
  const [images, setImages] = useState<PromptImage[]>([]);
  const [attachFailed, setAttachFailed] = useState(false);
  const [at, setAt] = useState<ReturnType<typeof mentionAt>>(null);
  const [result, setResult] = useState<{ query: string; paths: string[] }>();
  const [marked, setMarked] = useState(0);
  const query = at?.query;
  // What an earlier word found stays listed until this one answers.
  const found = query === undefined ? [] : (result?.paths ?? []);
  useEffect(() => {
    if (query === undefined) return;
    let latest = true;
    void unwrap(commands.searchWorktreeFiles(worktree, "", query, false, true))
      .then((files) => {
        if (!latest) return;
        const paths = files.slice(0, 8).map((file) => file.path);
        setResult({ query, paths });
        setMarked(0);
      })
      .catch(() => latest && setResult({ query, paths: [] }));
    return () => {
      latest = false;
    };
  }, [worktree, query]);

  const choose = (path: string) => {
    if (!at) return;
    const next = mention(text, at, path);
    setText(next.text);
    setAt(null);
    // After React has put the text in the field.
    requestAnimationFrame(() => {
      field.current?.focus();
      field.current?.setSelectionRange(next.cursor, next.cursor);
    });
  };
  const paste = async (files: File[]) => {
    const read = await Promise.all(files.filter(isImage).map(toPromptImage));
    add(read);
  };
  const add = (more: PromptImage[]) =>
    setImages((own) => [...own, ...more].slice(0, MAX_IMAGES));
  const attach = async () => {
    setAttachFailed(false);
    // A bot's conversation has no folder; its name tells where the files are to go.
    const picked = await unwrap(
      commands.chatPickAttachments(worktree || chat),
    ).catch(() => null);
    if (!picked) return setAttachFailed(true);
    add(picked.images);
    if (picked.files.length > 0) {
      const named = picked.files.map((path) => `@${path} `).join("");
      setText((own) => own + (own && !/\s$/.test(own) ? " " : "") + named);
    }
    field.current?.focus();
  };
  const submit = (stopFirst = false) => {
    if (!text.trim() && images.length === 0) return;
    // Nothing to plan yet.
    if (text.trim() === "/plan" && images.length === 0) return;
    const { send, sendTo } = useChatStore.getState();
    if (botName === undefined) void send(worktree, text.trim(), images);
    else
      // Queued first, so the stopped turn hands over to it.
      void sendTo(chat, text.trim(), images).then(() => {
        if (stopFirst) useChatStore.getState().stop(chat);
      });
    setText("");
    setImages([]);
    setAt(null);
  };
  const open = at !== null && found.length > 0;

  return (
    <div className="mx-auto w-full max-w-4xl px-4 pt-1 pb-3">
      {waiting && waiting.length > 0 && (
        <ul
          aria-label={copy.chat.queued}
          className="grid grid-cols-1 gap-1 pb-1"
        >
          {waiting.map((message, index) => (
            <li
              key={index}
              className="flex h-7 items-center gap-2 rounded-md bg-muted/40 pr-1 pl-3 text-nested text-muted-foreground"
            >
              <span className="min-w-0 flex-1 truncate">
                {message.text || copy.chat.imageTitle}
              </span>
              {message.held && (
                <span className="shrink-0 text-meta">
                  {copy.chat.waitingMachine}
                </span>
              )}
              <TooltipIconButton
                size="icon-xs"
                label={copy.chat.unqueue(message.text.split("\n")[0]!)}
                onClick={() =>
                  useChatStore.getState().unqueue(chat, message.id)
                }
              >
                <XIcon />
              </TooltipIconButton>
            </li>
          ))}
        </ul>
      )}
      {pending && pending.length > 0 && (
        <ul
          aria-label={machineCopy.pendingList}
          className="grid grid-cols-1 gap-1 pb-1"
        >
          {pending.map((message, index) => {
            const name = message.text.split("\n")[0] || copy.chat.imageTitle;
            return (
              <li
                key={index}
                className="flex h-7 items-center gap-2 rounded-md bg-muted/40 pr-1 pl-3 text-nested text-muted-foreground"
              >
                <span className="font-medium">{machineCopy.pending}</span>
                <span className="min-w-0 flex-1 truncate">{name}</span>
                <TooltipIconButton
                  size="icon-xs"
                  label={machineCopy.editPending(name)}
                  onClick={() => {
                    // What is already being typed stays below it.
                    setText((draft) =>
                      draft ? `${message.text}\n${draft}` : message.text,
                    );
                    add(message.images);
                    useChatStore.getState().unpend(chat, index);
                    field.current?.focus();
                  }}
                >
                  <PencilSimpleIcon />
                </TooltipIconButton>
                <TooltipIconButton
                  size="icon-xs"
                  label={machineCopy.deletePending(name)}
                  onClick={() => useChatStore.getState().unpend(chat, index)}
                >
                  <XIcon />
                </TooltipIconButton>
              </li>
            );
          })}
        </ul>
      )}
      {attachFailed && (
        <p role="alert" className="px-3 text-meta text-destructive">
          {copy.chat.attachFailed}
        </p>
      )}
      {/* One box: the field draws nothing of its own, and the caret shows the focus. */}
      {open && (
        <ul
          id="chat-mentions"
          role="listbox"
          aria-label={copy.chat.files}
          className="mb-1 grid grid-cols-1 gap-0.5 rounded-lg bg-popover p-1 shadow-md"
        >
          {found.map((path, index) => (
            <li
              key={path}
              id={`chat-mention-${index}`}
              role="option"
              aria-selected={index === marked}
              // Before the field loses focus.
              onPointerDown={(event) => {
                event.preventDefault();
                choose(path);
              }}
              className={cn(
                "cursor-pointer truncate rounded-md px-2 py-1 font-mono text-nested",
                index === marked && "bg-muted",
              )}
            >
              {path}
            </li>
          ))}
        </ul>
      )}
      <div className="grid grid-cols-1 gap-1 rounded-lg bg-card p-2">
        {images.length > 0 && (
          <ul className="flex flex-wrap gap-2 px-1.5 pt-1">
            {images.map((image, index) => (
              <li key={index} className="flex items-start gap-0.5">
                <img
                  src={imageUrl(image)}
                  alt={copy.chat.attached(index + 1)}
                  className="h-14 rounded-md"
                />
                <TooltipIconButton
                  size="icon-xs"
                  label={copy.chat.removeImage(index + 1)}
                  onClick={() =>
                    setImages((own) => own.filter((_, i) => i !== index))
                  }
                >
                  <XIcon />
                </TooltipIconButton>
              </li>
            ))}
          </ul>
        )}
        <Textarea
          ref={field}
          // A channel has several agents, so its box is named after the channel.
          aria-label={
            channel
              ? copy.bots.channels.placeholder(botName!.slice(1))
              : copy.chat.composerLabel
          }
          placeholder={
            botName === undefined
              ? copy.chat.composerPlaceholder
              : channel
                ? // The channel's name carries its "#", which the text adds too.
                  copy.bots.channels.placeholder(botName.slice(1))
                : copy.bots.chat.placeholder(botName)
          }
          value={text}
          rows={1}
          className="max-h-52 transition-[height] duration-150 motion-reduce:transition-none bg-transparent min-h-0 px-1.5 py-3 focus-visible:border-transparent focus-visible:ring-0 dark:bg-transparent"
          aria-controls={open ? "chat-mentions" : undefined}
          aria-activedescendant={open ? `chat-mention-${marked}` : undefined}
          onChange={(event) => {
            const { value, selectionStart } = event.target;
            setText(value);
            // Mentions name files of a worktree.
            if (botName === undefined) setAt(mentionAt(value, selectionStart));
          }}
          onBlur={() => setAt(null)}
          onPaste={(event) => {
            if (channel) return;
            const files = [...event.clipboardData.files];
            if (files.some(isImage)) {
              event.preventDefault();
              void paste(files);
            } else if (!event.clipboardData.getData("text/plain")) {
              // WebKitGTK can leave a copied picture out of the event.
              void unwrap(commands.chatClipboardImage()).then(
                (image) => image && add([image]),
              );
            }
          }}
          onKeyDown={(event) => {
            if (open) {
              const step =
                event.key === "ArrowDown"
                  ? 1
                  : event.key === "ArrowUp"
                    ? -1
                    : 0;
              if (step) {
                event.preventDefault();
                setMarked((marked + step + found.length) % found.length);
                return;
              }
              if (event.key === "Enter" || event.key === "Tab") {
                event.preventDefault();
                choose(found[marked]!);
                return;
              }
              if (event.key === "Escape") {
                event.preventDefault();
                setAt(null);
                return;
              }
            }
            if (event.key !== "Enter" || event.shiftKey) return;
            if (event.nativeEvent.isComposing) return;
            event.preventDefault();
            submit();
          }}
        />
        {/* In a narrow column the picks take a second line instead of running out. */}
        <div className="flex flex-wrap items-center gap-1">
          {!channel && (
            <TooltipIconButton
              label={copy.chat.attach}
              onClick={() => void attach()}
            >
              <PlusIcon />
            </TooltipIconButton>
          )}
          {botName === undefined && (
            <>
              <Select
                value={agent}
                disabled={started}
                onValueChange={(value) =>
                  useChatStore.getState().choose(chat, toChatAgent(value))
                }
              >
                <SelectTrigger
                  aria-label={copy.chat.agentLabel}
                  className={QUIET_TRIGGER}
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {CHAT_AGENTS.map((id) => (
                    <SelectItem key={id} value={id}>
                      <AgentBrandIcon harness={id} />
                      {copy.chat.agents[id]}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
              <ModelPicker chat={chat} agent={agent} worktree={worktree} />
            </>
          )}
          <span className="flex-1" />
          <Speed chat={chat} />
          {(busy || hostWorking) && (
            <TooltipIconButton
              label={copy.chat.stop}
              variant="default"
              onClick={() => useChatStore.getState().stop(chat)}
            >
              <StopIcon weight="fill" />
            </TooltipIconButton>
          )}
          {botName !== undefined &&
            busy &&
            (text.trim() || images.length > 0) && (
              <TooltipIconButton
                label={copy.chat.stopAndSend}
                onClick={() => submit(true)}
              >
                <PaperPlaneRightIcon />
              </TooltipIconButton>
            )}
          {/* While the agent works, what is typed waits its turn. */}
          {(!busy || text.trim() || images.length > 0) && (
            <TooltipIconButton
              label={busy ? copy.chat.queueSend : copy.chat.send}
              variant="default"
              disabled={!text.trim() && images.length === 0}
              onClick={() => submit()}
            >
              <ArrowUpIcon />
            </TooltipIconButton>
          )}
        </div>
      </div>
    </div>
  );
});
