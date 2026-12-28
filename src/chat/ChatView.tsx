import { useEffect, useRef, useState } from "react";
import {
  ArrowUpIcon,
  CaretRightIcon,
  PlusIcon,
  StopIcon,
} from "@phosphor-icons/react";

import type { ToolActivity } from "@/bindings";
import { ChatMarkdown } from "@/bots/BotMarkdown";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";

import { useChatStore } from "./chat-store";
import {
  chatRows,
  emptyTranscript,
  workedFor,
  type ChatRow,
  type StepItem,
} from "./chat-transcript";

export function ChatView({ worktree }: { worktree: string }) {
  const { items, busy } = useChatStore(
    (state) => state.byWorktree[worktree] ?? emptyTranscript,
  );
  const log = useRef<HTMLDivElement>(null);
  const atEnd = useRef(true);

  useEffect(() => {
    const element = log.current;
    if (element && atEnd.current) element.scrollTop = element.scrollHeight;
  }, [items]);

  return (
    <section
      aria-label={copy.chat.title}
      className="flex h-full min-h-0 flex-col"
    >
      <div
        ref={log}
        role="log"
        aria-label={copy.chat.title}
        tabIndex={0}
        onScroll={({ currentTarget: at }) => {
          atEnd.current = at.scrollHeight - at.scrollTop - at.clientHeight < 40;
        }}
        className="min-h-0 flex-1 overflow-y-auto px-4"
      >
        <div className="mx-auto grid max-w-3xl grid-cols-1 gap-3 py-3 text-ui">
          {items.length === 0 && (
            <div className="py-10 text-center">
              <h2 className="text-sm font-medium">{copy.chat.emptyTitle}</h2>
              <p className="mt-1 text-muted-foreground">
                {copy.chat.emptyBody}
              </p>
            </div>
          )}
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
    </section>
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
        <div className="justify-self-end rounded-lg border border-hairline bg-card px-3 py-2 whitespace-pre-wrap">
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
      return (
        <div className="grid grid-cols-1 gap-2 rounded-lg border border-hairline bg-card p-3">
          <h3 className="font-medium">{copy.chat.permissionTitle}</h3>
          <ToolLine tool={item.tool} />
          <Diffs tool={item.tool} />
          <div className="flex flex-wrap gap-2">
            {item.choices.map((choice) => (
              <Button
                key={choice.id}
                size="sm"
                variant={choice.kind === "allow_once" ? "default" : "outline"}
                onClick={() =>
                  useChatStore.getState().answer(worktree, item.id, choice.id)
                }
              >
                {choice.name}
              </Button>
            ))}
          </div>
        </div>
      );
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

function ToolLine({ tool }: { tool: ToolActivity }) {
  return (
    <p className="truncate font-mono text-nested text-muted-foreground">
      {tool.title ?? tool.kind ?? copy.chat.tool}
      {tool.status && ` · ${tool.status.replace("_", " ")}`}
    </p>
  );
}

/** What the person is about to allow. */
function Diffs({ tool }: { tool: ToolActivity }) {
  return tool.diffs.map((diff) => (
    <div
      key={diff.path}
      tabIndex={0}
      className="max-h-60 overflow-auto rounded-md border border-hairline font-mono text-nested"
    >
      <p className="border-b border-hairline px-2 py-1 break-all">
        {diff.path}
      </p>
      {diff.oldText && (
        <pre className="bg-diff-removed/10 px-2 py-1">
          <span className="sr-only">{copy.chat.before}: </span>
          {diff.oldText}
        </pre>
      )}
      <pre className="bg-diff-added/10 px-2 py-1">
        <span className="sr-only">{copy.chat.after}: </span>
        {diff.newText}
      </pre>
    </div>
  ));
}

function Composer({ worktree, busy }: { worktree: string; busy: boolean }) {
  const [text, setText] = useState("");
  const submit = () => {
    if (busy || !text.trim()) return;
    void useChatStore.getState().send(worktree, text.trim());
    setText("");
  };

  return (
    <div className="mx-auto flex w-full max-w-3xl items-end gap-2 px-4 pt-1 pb-3">
      <Textarea
        aria-label={copy.chat.composerLabel}
        placeholder={copy.chat.composerPlaceholder}
        value={text}
        rows={2}
        className="max-h-40"
        onChange={(event) => setText(event.target.value)}
        onKeyDown={(event) => {
          if (event.key !== "Enter" || event.shiftKey) return;
          if (event.nativeEvent.isComposing) return;
          event.preventDefault();
          submit();
        }}
      />
      {busy ? (
        <TooltipIconButton
          label={copy.chat.stop}
          onClick={() => useChatStore.getState().stop(worktree)}
        >
          <StopIcon />
        </TooltipIconButton>
      ) : (
        <TooltipIconButton
          label={copy.chat.send}
          disabled={!text.trim()}
          onClick={submit}
        >
          <ArrowUpIcon />
        </TooltipIconButton>
      )}
    </div>
  );
}
