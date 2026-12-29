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
import { ModeSelect } from "@/chat/ModeSelect";
import { QuestionCard } from "@/chat/QuestionCard";
import { XIcon } from "@/components/icons/line-icons";
import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useCallback,
} from "react";
import {
  ArrowUpIcon,
  CaretRightIcon,
  PlusIcon,
  StopIcon,
} from "@phosphor-icons/react";

import { ChatMarkdown } from "@/bots/BotMarkdown";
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

import lynxLogo from "../../assets/logo.svg";

import { ModelPicker, QUIET_TRIGGER } from "./ModelPicker";
import { PermissionCard, ToolLine } from "./PermissionCard";
import { CHAT_AGENTS, chatKey, toChatAgent, useChatStore } from "./chat-store";
import { SessionPlace } from "./SessionPlace";
import {
  chatRows,
  emptyTranscript,
  tokensPerSecond,
  workedFor,
  type ChatRow,
  type StepItem,
} from "./chat-transcript";

export function ChatView({ worktree }: { worktree: string }) {
  const chat = useChatStore((state) => chatKey(state, worktree));
  const draft = useChatStore((state) => !state.current[worktree]);
  const { items, busy } = useChatStore(
    (state) => state.transcripts[chat] ?? emptyTranscript,
  );
  const empty = items.length === 0;
  const log = useRef<HTMLDivElement>(null);
  const atEnd = useRef(true);

  // Both lists are asked for up front, so switching agents does not wait.
  useEffect(() => {
    void useChatStore.getState().loadModels("opencode");
    void useChatStore.getState().loadModels("claude");
    void useChatStore.getState().loadModels("codex");
  }, []);

  useEffect(() => {
    const element = log.current;
    if (element && atEnd.current) element.scrollTop = element.scrollHeight;
  }, [items]);

  return (
    <section
      aria-label={copy.chat.title}
      // An empty conversation puts the composer in the middle, under the mark.
      className={cn("flex h-full min-h-0 flex-col", empty && "justify-center")}
    >
      {empty && (
        <div className="flex items-center justify-center gap-4 pb-6 opacity-15">
          <h2 className="sr-only">{copy.chat.emptyTitle}</h2>
          <img src={lynxLogo} alt="" className="size-16 grayscale" />
          <span aria-hidden className="text-6xl font-semibold tracking-tight">
            Lynx
          </span>
        </div>
      )}
      <div
        ref={log}
        role="log"
        aria-label={copy.chat.title}
        tabIndex={0}
        onScroll={({ currentTarget: at }) => {
          atEnd.current = at.scrollHeight - at.scrollTop - at.clientHeight < 40;
        }}
        className={cn("min-h-0 flex-1 overflow-y-auto px-4", empty && "hidden")}
      >
        <div className="mx-auto grid max-w-3xl grid-cols-1 gap-3 py-3 text-ui">
          {chatRows(items).map((item, index) => (
            <Item key={index} item={item} chat={chat} worktree={worktree} />
          ))}
          {/* The turn line ticks every second, so only this is announced. */}
          <p role="status" className="sr-only">
            {busy ? copy.chat.working : ""}
          </p>
        </div>
      </div>
      {/* One draft field, so what is typed survives picking where to run it. */}
      <Composer
        key={draft ? "draft" : chat}
        chat={chat}
        worktree={worktree}
        busy={busy}
      />
      {/* Room below keeps the composer above the middle, where the eye goes. */}
      {empty && <SessionPlace worktree={worktree} />}
    </section>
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

/** Lives in the top bar, with the other controls of the workspace. */
export function NewConversation({ worktree }: { worktree: string }) {
  const draft = useChatStore(
    (state) => !state.current[worktree] && !state.terminal[worktree],
  );
  return (
    <Button
      variant="ghost"
      disabled={draft}
      onClick={() => useChatStore.getState().fresh(worktree)}
    >
      <PlusIcon />
      {copy.chat.newConversation}
    </Button>
  );
}

/** The reply, with the images it names read from the worktree. */
function Reply({ text, worktree }: { text: string; worktree: string }) {
  const image = useCallback(
    ({ src, alt }: { src?: string | Blob; alt?: string }) => (
      <WorktreeImage
        worktree={worktree}
        source={typeof src === "string" ? src : ""}
        alt={alt ?? ""}
      />
    ),
    [worktree],
  );
  return <ChatMarkdown image={image}>{text}</ChatMarkdown>;
}

function Item({
  item,
  chat,
  worktree,
}: {
  item: ChatRow;
  chat: string;
  worktree: string;
}) {
  switch (item.kind) {
    case "user":
      return (
        <div className="grid max-w-full gap-2 justify-self-end rounded-lg bg-card px-3 py-2 whitespace-pre-wrap">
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
        </div>
      );
    case "assistant":
      return (
        <div className="min-w-0 break-words">
          <span className="sr-only">{copy.chat.agent}: </span>
          <Reply text={item.text} worktree={worktree} />
        </div>
      );
    case "turn":
      return <Turn {...item} />;
    case "permission":
      return <PermissionCard chat={chat} item={item} />;
    case "question":
      return <QuestionCard chat={chat} item={item} />;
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

function Turn({
  startedAt,
  endedAt,
  steps,
}: {
  startedAt: number;
  endedAt?: number;
  steps: StepItem[];
}) {
  const [open, setOpen] = useState(false);
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (endedAt !== undefined) return;
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [endedAt]);

  return (
    <div className="grid grid-cols-1 gap-2">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="flex items-center gap-1.5 rounded-md text-nested text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
      >
        <CaretRightIcon
          aria-hidden
          className={cn("size-3 shrink-0", open && "rotate-90")}
        />
        <span>
          {copy.chat.workedFor(workedFor((endedAt ?? now) - startedAt))}
        </span>
        <span aria-hidden>·</span>
        <span>{copy.chat.steps(steps.length)}</span>
        <span aria-hidden className="h-px flex-1 bg-hairline" />
      </button>
      <ToolImages steps={steps} />
      {!open && endedAt === undefined && <Live step={steps.at(-1)} />}
      {open &&
        steps.map((step, index) =>
          step.kind === "tool" ? (
            <ToolLine key={index} tool={step.tool} />
          ) : (
            <p
              key={index}
              className="text-nested whitespace-pre-wrap text-muted-foreground"
            >
              <span className="sr-only">{copy.chat.thought}: </span>
              {step.text}
            </p>
          ),
        )}
    </div>
  );
}

/** What the tools gave back to look at, in sight with the turn closed. */
function ToolImages({ steps }: { steps: StepItem[] }) {
  const shown = steps.flatMap((step) =>
    step.kind === "tool"
      ? (step.tool.images ?? []).map((image) => ({ image, tool: step.tool }))
      : [],
  );
  if (shown.length === 0) return null;
  return (
    <div className="flex flex-wrap gap-2">
      {shown.map(({ image, tool }, index) => (
        <ChatImage
          key={index}
          src={imageUrl(image)}
          alt={tool.title ?? copy.chat.imageTitle}
        />
      ))}
    </div>
  );
}

/** What the agent is doing right now, without opening the turn. */
function Live({ step }: { step?: StepItem }) {
  if (step?.kind === "tool") return <ToolLine tool={step.tool} />;
  const latest = step?.text.trim().split("\n").at(-1);
  return (
    <p className="truncate text-nested text-muted-foreground">
      <span className="animate-pulse motion-reduce:animate-none">
        {copy.chat.thought}…
      </span>{" "}
      {latest}
    </p>
  );
}

function Composer({
  chat,
  worktree,
  busy,
}: {
  chat: string;
  worktree: string;
  busy: boolean;
}) {
  const [text, setText] = useState("");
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
  // A conversation keeps its agent: another one would not know what was said.
  const started = useChatStore(
    (state) => (state.transcripts[chat]?.items.length ?? 0) > 0,
  );
  const waiting = useChatStore((state) => state.queue[chat]);
  const [images, setImages] = useState<PromptImage[]>([]);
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
    const picked = await unwrap(commands.chatPickAttachments(worktree));
    add(picked.images);
    if (picked.files.length > 0) {
      const named = picked.files.map((path) => `@${path} `).join("");
      setText((own) => own + (own && !/\s$/.test(own) ? " " : "") + named);
    }
    field.current?.focus();
  };
  const submit = () => {
    if (!text.trim() && images.length === 0) return;
    void useChatStore.getState().send(worktree, text.trim(), images);
    setText("");
    setImages([]);
    setAt(null);
  };
  const open = at !== null && found.length > 0;

  return (
    <div className="mx-auto w-full max-w-3xl px-4 pt-1 pb-3">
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
              <TooltipIconButton
                size="icon-xs"
                label={copy.chat.unqueue(message.text.split("\n")[0]!)}
                onClick={() => useChatStore.getState().unqueue(chat, index)}
              >
                <XIcon />
              </TooltipIconButton>
            </li>
          ))}
        </ul>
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
          aria-label={copy.chat.composerLabel}
          placeholder={copy.chat.composerPlaceholder}
          value={text}
          rows={1}
          className="max-h-52 transition-[height] duration-150 motion-reduce:transition-none bg-transparent min-h-0 px-1.5 py-3 focus-visible:border-transparent focus-visible:ring-0 dark:bg-transparent"
          aria-controls={open ? "chat-mentions" : undefined}
          aria-activedescendant={open ? `chat-mention-${marked}` : undefined}
          onChange={(event) => {
            const { value, selectionStart } = event.target;
            setText(value);
            setAt(mentionAt(value, selectionStart));
          }}
          onBlur={() => setAt(null)}
          onPaste={(event) => {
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
        <div className="flex items-center gap-1">
          <TooltipIconButton
            label={copy.chat.attach}
            onClick={() => void attach()}
          >
            <PlusIcon />
          </TooltipIconButton>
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
          <ModelPicker chat={chat} agent={agent} />
          <ModeSelect chat={chat} className={QUIET_TRIGGER} />
          <span className="flex-1" />
          <Speed chat={chat} />
          {busy && (
            <TooltipIconButton
              label={copy.chat.stop}
              variant="default"
              onClick={() => useChatStore.getState().stop(chat)}
            >
              <StopIcon weight="fill" />
            </TooltipIconButton>
          )}
          {/* While the agent works, what is typed waits its turn. */}
          {(!busy || text.trim() || images.length > 0) && (
            <TooltipIconButton
              label={busy ? copy.chat.queueSend : copy.chat.send}
              variant="default"
              disabled={!text.trim() && images.length === 0}
              onClick={submit}
            >
              <ArrowUpIcon />
            </TooltipIconButton>
          )}
        </div>
      </div>
    </div>
  );
}
