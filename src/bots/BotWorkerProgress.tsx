import {
  CheckCircleIcon,
  CircleNotchIcon,
  ClockIcon,
  PauseCircleIcon,
  QuestionIcon,
  WarningCircleIcon,
  XCircleIcon,
  type Icon,
} from "@phosphor-icons/react";

import { cn } from "@/lib/utils";
import {
  countProgress,
  sortedProgress,
  type WorkerProgressRow,
  type WorkerProgressState,
} from "@/bots/bot-worker-progress";
import { copy } from "@/ui-copy";

// The state is always named in text; the icon and colour only repeat it.
const STATE_ICON: Record<WorkerProgressState, Icon> = {
  waiting: ClockIcon,
  running: CircleNotchIcon,
  needsYou: QuestionIcon,
  turnEnded: WarningCircleIcon,
  done: CheckCircleIcon,
  failed: XCircleIcon,
  stopped: PauseCircleIcon,
};

const STATE_TONE: Record<WorkerProgressState, string> = {
  waiting: "text-muted-foreground",
  running: "text-live",
  needsYou: "text-foreground",
  turnEnded: "text-foreground",
  done: "text-muted-foreground",
  failed: "text-destructive",
  stopped: "text-muted-foreground",
};

/**
 * The workers a bot's thread started, most urgent first. It shows states only, never a worker's output, and the
 * summary line is read again when a count changes, so a screen reader hears what needs the person.
 */
export function BotWorkerProgress({
  rows,
}: {
  rows: readonly WorkerProgressRow[];
}) {
  if (rows.length === 0) return null;
  const counts = countProgress(rows);

  return (
    <section
      aria-label={copy.team.progress.title}
      className="flex flex-col gap-1.5 border-b px-4 py-2"
    >
      <p aria-live="polite" className="text-meta text-muted-foreground">
        {copy.team.progress.summary(counts.needsYou, counts.running)}
      </p>
      <ul className="grid grid-cols-1 gap-1">
        {sortedProgress(rows).map((row) => {
          const StateIcon = STATE_ICON[row.state];
          return (
            <li
              key={row.memberId}
              className="flex min-w-0 items-center gap-2 text-nested"
            >
              <StateIcon
                aria-hidden
                className={cn(
                  "size-3.5 shrink-0",
                  STATE_TONE[row.state],
                  row.state === "running" &&
                    "animate-spin motion-reduce:animate-none",
                )}
              />
              <span className="min-w-0 flex-1 truncate">{row.role}</span>
              <span className="text-meta shrink-0 text-muted-foreground">
                {copy.team.progress.state[row.state]}
              </span>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
