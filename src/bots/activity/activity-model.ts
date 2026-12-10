import type {
  ActivityKind,
  ActivityOutcome,
  ActivityRun,
  BotWorkStatus,
} from "@/bindings";

export const groups = ["needs", "working", "waiting", "closed"] as const;
type Group = (typeof groups)[number];

export function groupOf(status: BotWorkStatus): Group {
  switch (status) {
    case "needsYou":
      return "needs";
    case "queued":
    case "waiting":
    case "disconnected":
    case "unknown":
    case "turnEnded":
      return "waiting";
    case "working":
      return "working";
    case "done":
    case "failed":
    case "stopped":
      return "closed";
  }
}

export function groupSteps(run: Pick<ActivityRun, "steps">) {
  const rows: {
    id: number;
    kind: ActivityKind;
    state: ActivityOutcome;
    count: number;
  }[] = [];
  for (const step of run.steps) {
    const last = rows.at(-1);
    if (last?.kind === step.kind && last.state === step.state) last.count++;
    else rows.push({ ...step, count: 1 });
  }
  return rows;
}

export function channelWorkOrigin(bot: string, channel: string) {
  return `bot:${bot}:ch-${channel}`;
}
