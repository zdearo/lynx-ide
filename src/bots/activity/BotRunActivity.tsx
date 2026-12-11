import { memo } from "react";
import {
  CaretDownIcon,
  CheckIcon,
  CircleNotchIcon,
} from "@phosphor-icons/react";

import type { ActivityRun } from "@/bindings";
import {
  noActivity,
  useBotActivityStore,
} from "@/bots/activity/bot-activity-store";
import { groupSteps } from "@/bots/activity/activity-model";
import { useNow } from "@/hooks/use-now";
import { copy } from "@/ui-copy";

const text = copy.bots.activity;

export const BotRunActivity = memo(function BotRunActivity({
  thread,
  replyId,
  live = false,
}: {
  thread: string;
  replyId?: string;
  live?: boolean;
}) {
  const run = useBotActivityStore((state) => {
    const view = state[thread] ?? noActivity;
    return live ? view.running : replyId ? view.byReply[replyId] : null;
  });
  if (!run) return null;
  return run.state === "running" ? (
    <LiveActivity run={run} />
  ) : (
    <SettledActivity run={run} />
  );
});

function LiveActivity({ run }: { run: ActivityRun }) {
  const now = useNow(1000);
  const working = [...run.steps]
    .reverse()
    .find((step) => step.state === "running");
  return (
    <div
      data-bot-activity="live"
      className="my-1 flex min-w-0 items-center gap-1.5 text-meta text-muted-foreground"
    >
      <CircleNotchIcon
        aria-hidden="true"
        className="size-3 shrink-0 animate-spin motion-reduce:animate-none"
      />
      <span role="status">
        {working ? text.liveStep[working.kind] : text.working}
      </span>
      <span aria-hidden="true" className="tabular-nums">
        {duration(now - (run.startedAtMs ?? now))}
      </span>
    </div>
  );
}

function SettledActivity({ run }: { run: ActivityRun }) {
  const started = run.startedAtMs ?? 0;
  const interval = (run.finishedAtMs ?? started) - started;
  const grouped = groupSteps(run);
  const failed = run.steps.filter((step) => step.state === "failed").length;
  const title =
    run.state === "interrupted"
      ? text.interrupted
      : run.state === "failed"
        ? text.failed
        : run.state === "stopped"
          ? text.stopped
          : text.workedFor(duration(interval));
  return (
    <details
      data-bot-activity={run.state}
      className="group/activity my-1 text-meta text-muted-foreground"
    >
      <summary className="flex min-h-6 cursor-pointer list-none items-center gap-1.5 rounded-sm focus-visible:ring-2 focus-visible:ring-ring [&::-webkit-details-marker]:hidden">
        <CaretDownIcon
          aria-hidden="true"
          className="size-3 shrink-0 -rotate-90 group-open/activity:rotate-0"
        />
        <span>{title}</span>
        {run.steps.length > 0 && (
          <span>· {text.actions(run.steps.length + run.omitted)}</span>
        )}
        {failed > 0 && (
          <span className="text-destructive">· {text.failures(failed)}</span>
        )}
      </summary>
      <ol className="ml-1.5 mt-1 space-y-1 border-l border-border pl-3">
        {grouped.map(({ id, kind, state, count }) => (
          <li key={id} className="flex items-center gap-1.5">
            {state === "finished" && (
              <CheckIcon className="size-3" aria-hidden="true" />
            )}
            <span>
              {text.step[kind]}
              {count > 1 && ` ×${count}`}
            </span>
            <span
              className={state === "failed" ? "text-destructive" : undefined}
            >
              · {text.outcome[state]}
            </span>
          </li>
        ))}
        {run.omitted > 0 && <li>{text.more(run.omitted)}</li>}
        {grouped.length === 0 && <li>{text.noDetails}</li>}
      </ol>
    </details>
  );
}

function duration(ms: number) {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  return seconds >= 60
    ? `${Math.floor(seconds / 60)}m ${seconds % 60}s`
    : `${seconds}s`;
}
