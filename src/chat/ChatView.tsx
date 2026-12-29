import { useEffect, useLayoutEffect, useRef, useState } from "react";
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
import { useWorkspaceStore } from "@/workspace/workspace-store";

import lynxLogo from "../../assets/logo.svg";

import { ModelPicker, QUIET_TRIGGER } from "./ModelPicker";
import { PermissionCard, ToolLine } from "./PermissionCard";
import { useChatStore } from "./chat-store";
import {
  chatRows,
  emptyTranscript,
  tokensPerSecond,
  workedFor,
  type ChatRow,
  type StepItem,
} from "./chat-transcript";

export function ChatView({ worktree }: { worktree: string }) {
  const { items, busy } = useChatStore(
    (state) => state.byWorktree[worktree] ?? emptyTranscript,
  );
  const empty = items.length === 0;
  const log = useRef<HTMLDivElement>(null);
  const atEnd = useRef(true);

  // Both lists are asked for up front, so switching agents does not wait.
  useEffect(() => {
    void useChatStore.getState().loadModels("opencode");
    void useChatStore.getState().loadModels("claude");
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
            <Item key={index} item={item} worktree={worktree} />
          ))}
          {/* The turn line ticks every second, so only this is announced. */}
          <p role="status" className="sr-only">
            {busy ? copy.chat.working : ""}
          </p>
        </div>
      </div>
      <Composer key={worktree} worktree={worktree} busy={busy} />
      {/* Room below keeps the composer above the middle, where the eye goes. */}
      {empty && <Place worktree={worktree} />}
    </section>
  );
}

/** How fast the answer is being written, or the last one was. */
function Speed({ worktree }: { worktree: string }) {
  const speed = useChatStore((state) =>
    tokensPerSecond(state.byWorktree[worktree]?.stream),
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

/** Where the first message will run. */
function Place({ worktree }: { worktree: string }) {
  const place = useWorkspaceStore((state) => {
    for (const repo of state.repos) {
      const entry = state.worktrees[repo.id]?.find((w) => w.path === worktree);
      if (entry) return `${repo.name} / ${entry.branch ?? entry.name}`;
    }
    return "";
  });
  return (
    <div className="mx-auto flex w-full max-w-3xl justify-between gap-4 px-6 pb-[20vh] text-meta text-muted-foreground">
      <span className="shrink-0">{place}</span>
      <span className="truncate">{worktree}</span>
    </div>
  );
}

/** Lives in the top bar, with the other controls of the workspace. */
export function NewConversation({ worktree }: { worktree: string }) {
  const empty = useChatStore(
    (state) => !state.byWorktree[worktree]?.items.length,
  );
  return (
    <Button
      variant="ghost"
      size="sm"
      disabled={empty}
      onClick={() => useChatStore.getState().startOver(worktree)}
    >
      <PlusIcon />
      <span className="max-[1000px]:sr-only">{copy.chat.newConversation}</span>
    </Button>
  );
}

function Item({ item, worktree }: { item: ChatRow; worktree: string }) {
  switch (item.kind) {
    case "user":
      return (
        <div className="justify-self-end rounded-lg bg-card px-3 py-2 whitespace-pre-wrap">
          <span className="sr-only">{copy.chat.you}: </span>
          {item.text}
        </div>
      );
    case "assistant":
      return (
        <div className="min-w-0 break-words">
          <span className="sr-only">{copy.chat.agent}: </span>
          <ChatMarkdown>{item.text}</ChatMarkdown>
        </div>
      );
    case "turn":
      return <Turn {...item} />;
    case "permission":
      return <PermissionCard worktree={worktree} item={item} />;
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

function Composer({ worktree, busy }: { worktree: string; busy: boolean }) {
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
  const agent = useChatStore((state) => state.agents[worktree] ?? "opencode");
  // A conversation keeps its agent: another one would not know what was said.
  const started = useChatStore(
    (state) => (state.byWorktree[worktree]?.items.length ?? 0) > 0,
  );
  const submit = () => {
    if (busy || !text.trim()) return;
    void useChatStore.getState().send(worktree, text.trim());
    setText("");
  };

  return (
    <div className="mx-auto w-full max-w-3xl px-4 pt-1 pb-3">
      {/* One box: the field draws nothing of its own, and the caret shows the focus. */}
      <div className="grid grid-cols-1 gap-1 rounded-lg bg-card p-2">
        <Textarea
          ref={field}
          aria-label={copy.chat.composerLabel}
          placeholder={copy.chat.composerPlaceholder}
          value={text}
          rows={1}
          className="max-h-52 transition-[height] duration-150 motion-reduce:transition-none bg-transparent min-h-0 px-1.5 py-3 focus-visible:border-transparent focus-visible:ring-0 dark:bg-transparent"
          onChange={(event) => setText(event.target.value)}
          onKeyDown={(event) => {
            if (event.key !== "Enter" || event.shiftKey) return;
            if (event.nativeEvent.isComposing) return;
            event.preventDefault();
            submit();
          }}
        />
        <div className="flex items-center gap-1">
          <Select
            value={agent}
            disabled={started}
            onValueChange={(value) =>
              useChatStore
                .getState()
                .choose(worktree, value === "claude" ? "claude" : "opencode")
            }
          >
            <SelectTrigger
              aria-label={copy.chat.agentLabel}
              className={QUIET_TRIGGER}
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {(["opencode", "claude"] as const).map((id) => (
                <SelectItem key={id} value={id}>
                  <AgentBrandIcon harness={id} />
                  {copy.chat.agents[id]}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <ModelPicker worktree={worktree} agent={agent} />
          <span className="flex-1" />
          <Speed worktree={worktree} />
          {busy ? (
            <TooltipIconButton
              label={copy.chat.stop}
              variant="default"
              onClick={() => useChatStore.getState().stop(worktree)}
            >
              <StopIcon weight="fill" />
            </TooltipIconButton>
          ) : (
            <TooltipIconButton
              label={copy.chat.send}
              variant="default"
              disabled={!text.trim()}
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
