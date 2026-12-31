import {
  CaretRightIcon,
  CheckCircleIcon,
  CircleNotchIcon,
  QuestionIcon,
  StopCircleIcon,
  StopIcon,
  UsersThreeIcon,
  XCircleIcon,
} from "@phosphor-icons/react";
import { useState, type ReactNode, useEffect } from "react";
import { useShallow } from "zustand/react/shallow";

import { ChatMarkdown } from "@/bots/BotMarkdown";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import { TooltipIconButton } from "@/components/TooltipIconButton";
import { cn } from "@/lib/utils";
import { copy } from "@/ui-copy";
import { useWorkspaceStore } from "@/workspace/workspace-store";

import { useChatStore, type Worker } from "./chat-store";
import {
  emptyTranscript,
  plainLine,
  workedFor,
  type ChatItem,
  type StepItem,
  type Transcript,
} from "./chat-transcript";
import { PermissionCard } from "./PermissionCard";
import { QuestionCard } from "./QuestionCard";
import { ENTER, Reveal } from "./Reveal";
import { StepLine } from "./Steps";
import { useNow } from "./use-now";

/** The project a worker's folder belongs to, or the folder's own name. */
function projectOf(
  { repos, worktrees }: ReturnType<typeof useWorkspaceStore.getState>,
  folder: string | undefined,
) {
  if (!folder) return null;
  const repo = repos.find(
    (entry) =>
      entry.path === folder ||
      worktrees[entry.id]?.some((tree) => tree.path === folder),
  );
  return repo?.name ?? folder.split(/[/\\]/).pop() ?? null;
}

/** How many of its latest steps a working worker shows. */
const LIVE_STEPS = 3;

type State = "working" | "needsYou" | "finished" | "failed" | "stopped";

function stateOf({ items, busy }: Transcript): State {
  const last = items.at(-1);
  if (busy) {
    const asking = last?.kind === "permission" || last?.kind === "question";
    return asking ? "needsYou" : "working";
  }
  if (last?.kind === "notice") return "stopped";
  const failed =
    last?.kind === "error" ||
    (last?.kind === "assistant" && last.text.startsWith("FAILED"));
  return failed ? "failed" : "finished";
}

const ICONS = {
  working: {
    icon: CircleNotchIcon,
    tone: "animate-spin text-agent motion-reduce:animate-none",
    line: "border-agent",
  },
  needsYou: { icon: QuestionIcon, tone: "text-agent", line: "border-agent" },
  finished: {
    icon: CheckCircleIcon,
    tone: "text-diff-added animate-in zoom-in-50",
    line: "border-diff-added",
  },
  failed: {
    icon: XCircleIcon,
    tone: "text-destructive animate-in zoom-in-50",
    line: "border-destructive",
  },
  stopped: {
    icon: StopCircleIcon,
    tone: "text-muted-foreground",
    line: "border-hairline",
  },
} as const;

/** An elbow of the tree, from the line above to the item. */
function Branch({
  last,
  tone,
  children,
}: {
  last: boolean;
  tone: string;
  children: ReactNode;
}) {
  return (
    <li className={cn("relative min-w-0 pl-5", ENTER)}>
      <span
        aria-hidden
        className={cn(
          "absolute top-0 left-1.5 h-3.5 w-2.5 rounded-bl-md border-b border-l transition-colors duration-500",
          tone,
        )}
      />
      {!last && (
        <span
          aria-hidden
          className="absolute top-0 bottom-0 left-1.5 border-l border-hairline"
        />
      )}
      {children}
    </li>
  );
}

/** The workers an answer started, each with what it is doing. */
export function WorkersBlock({
  sessions,
  plain = false,
}: {
  sessions: string[];
  /** A bot's cards: task, project, state and result; the steps only when opened. */
  plain?: boolean;
}) {
  const workers = useChatStore((state) => state.workers);
  // Only its own workers': the conversation around it streams all the time.
  const transcripts = useChatStore(
    useShallow((state) =>
      sessions.map((session) => state.transcripts[session]),
    ),
  );
  useEffect(() => {
    for (const session of sessions) void useChatStore.getState().read(session);
  }, [sessions, workers]);
  const shown = sessions.flatMap((session, index) => {
    const worker = workers[session];
    const transcript = transcripts[index] ?? emptyTranscript;
    return worker ? [{ session, worker, transcript }] : [];
  });
  if (shown.length === 0) return null;
  const running = shown.filter(({ transcript }) => transcript.busy).length;
  return (
    <section
      aria-label={copy.chat.workers.label}
      data-workers
      className="grid grid-cols-1 gap-2 rounded-lg bg-muted/40 p-3"
    >
      <header className="flex items-center gap-2">
        <span className="flex size-7 shrink-0 items-center justify-center rounded-md bg-card">
          <UsersThreeIcon aria-hidden />
        </span>
        <h3 className="font-medium">{copy.chat.workers.label}</h3>
        <span
          className={cn(
            "ml-auto flex items-center gap-1.5 rounded-sm bg-card px-2 py-0.5 text-meta transition-colors duration-500",
            running ? "text-agent" : "text-diff-added",
          )}
        >
          <span
            aria-hidden
            className={cn(
              "size-1.5 rounded-full bg-current",
              running && "animate-pulse motion-reduce:animate-none",
            )}
          />
          {running
            ? copy.chat.workers.running(running)
            : copy.chat.workers.done(shown.length)}
        </span>
      </header>
      <ul className="grid grid-cols-1">
        {shown.map((entry, index) => (
          <WorkerRow
            key={entry.session}
            last={index === shown.length - 1}
            plain={plain}
            {...entry}
          />
        ))}
      </ul>
    </section>
  );
}

/** Says above the composer that workers are at it, for when their block is out of sight. */
export function WorkersRunning({ chat }: { chat: string }) {
  const count = useChatStore(
    (state) =>
      Object.entries(state.workers).filter(
        ([session, worker]) =>
          worker?.parent === chat && state.transcripts[session]?.busy,
      ).length,
  );
  if (count === 0) return null;
  return (
    <button
      type="button"
      onClick={() =>
        [...document.querySelectorAll("[data-workers]")]
          .at(-1)
          ?.scrollIntoView({ block: "nearest" })
      }
      className="mx-auto flex h-7 items-center gap-2 rounded-md px-2 text-meta text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
    >
      <CircleNotchIcon
        aria-hidden
        className="size-4 animate-spin motion-reduce:animate-none"
      />
      {copy.chat.workers.label} · {copy.chat.workers.running(count)}
    </button>
  );
}

function WorkerRow({
  session,
  worker,
  transcript,
  last,
  plain,
}: {
  plain: boolean;
  session: string;
  worker: Worker;
  transcript: Transcript;
  last: boolean;
}) {
  const [open, setOpen] = useState(false);
  const { items, busy } = transcript;
  const project = useWorkspaceStore((state) =>
    plain ? projectOf(state, worker.worktree) : null,
  );
  const state = stateOf(transcript);
  const { icon: Icon, tone, line } = ICONS[state];
  // A restored worker has a turn per task; the block shows the latest.
  const from = items.map((item) => item.kind).lastIndexOf("turn");
  const turn = items[from];
  const taken = items.slice(from + 1);
  const now = useNow(busy);
  const time =
    turn?.kind === "turn"
      ? workedFor((turn.endedAt ?? now) - turn.startedAt)
      : null;
  const answer = taken
    .filter(
      (item): item is Extract<ChatItem, { kind: "assistant" | "error" }> =>
        item.kind === "assistant" || item.kind === "error",
    )
    .at(-1);
  const steps = taken.filter(
    (item): item is StepItem =>
      item.kind === "tool" || (!plain && item.kind === "thought"),
  );
  const asked = taken.filter(
    (item) => item.kind === "permission" || item.kind === "question",
  );
  // Working, it shows the latest steps; done, they fold into its result.
  const hidden = busy && !open ? Math.max(0, steps.length - LIVE_STEPS) : 0;

  return (
    <Branch last={last} tone={line}>
      <div className="flex min-h-7 items-center gap-1">
        <button
          type="button"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
          className="flex min-h-7 min-w-0 flex-1 items-center gap-2 rounded-md px-1 text-left outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring"
        >
          <Icon
            key={state}
            aria-hidden
            className={cn("size-4 shrink-0", tone)}
          />
          <span className="sr-only">{copy.chat.workers[state]}: </span>
          <span className="truncate font-medium">{worker.task}</span>
          <span className="flex shrink-0 items-center gap-1 text-meta text-muted-foreground">
            <AgentBrandIcon harness={worker.agent} className="size-3.5" />
            {worker.role}
          </span>
          {project && (
            <span className="shrink-0 truncate text-meta text-muted-foreground">
              {project}
            </span>
          )}
          {plain && (
            <span
              aria-hidden
              className={cn(
                "shrink-0 text-meta",
                state === "working" || state === "needsYou"
                  ? "text-agent"
                  : state === "failed"
                    ? "text-destructive"
                    : "text-muted-foreground",
              )}
            >
              {copy.chat.workers[state]}
            </span>
          )}
          <span className="ml-auto shrink-0 font-mono text-meta text-muted-foreground tabular-nums">
            {time}
          </span>
          <CaretRightIcon
            aria-hidden
            className={cn(
              "size-3 shrink-0 transition-transform motion-reduce:transition-none",
              open && "rotate-90",
            )}
          />
        </button>
        {busy && (
          <TooltipIconButton
            label={copy.chat.workers.stop(worker.role)}
            size="icon-xs"
            onClick={() => useChatStore.getState().stopWorker(session)}
          >
            <StopIcon aria-hidden />
          </TooltipIconButton>
        )}
      </div>
      <div className="pl-1">
        <Reveal open={open || (busy && !plain)}>
          <ul className="grid grid-cols-1">
            {steps.slice(hidden).map((step, index, visible) => (
              <Branch
                key={hidden + index}
                last={index === visible.length - 1}
                tone={line}
              >
                <span className="flex min-h-7 min-w-0 items-center">
                  <StepLine
                    plain={plain}
                    step={step}
                    running={busy && index === visible.length - 1}
                  />
                </span>
              </Branch>
            ))}
          </ul>
        </Reveal>
        {asked.map((item) =>
          item.kind === "permission" ? (
            <PermissionCard
              key={item.id}
              chat={session}
              item={item}
              plain={plain}
            />
          ) : (
            <QuestionCard key={item.id} chat={session} item={item} />
          ),
        )}
        {!busy && answer && (
          <div className={cn("pb-1 pl-5 text-nested", ENTER)}>
            {open ? (
              <ChatMarkdown wideReplies>{answer.text}</ChatMarkdown>
            ) : (
              <p
                className={cn(
                  "truncate text-muted-foreground",
                  state === "failed" && "text-destructive",
                )}
              >
                {plainLine(answer.text)}
              </p>
            )}
          </div>
        )}
      </div>
    </Branch>
  );
}
