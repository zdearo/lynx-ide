/**
 * The progress of the workers a bot's thread started, as the backend's `team_worker_progress` reads it from the team's
 * tasks and reports. Its state is the task's own, or, while the task runs, the terminal's: a finished turn is not a
 * finished task, and no output is shown here.
 */
export type WorkerProgressState =
  | "waiting"
  | "running"
  | "needsYou"
  | "turnEnded"
  | "done"
  | "failed"
  | "stopped";

export interface WorkerProgressRow {
  memberId: string;
  role: string;
  state: WorkerProgressState;
}

/** The states from the most urgent to the least: what needs the person first, what did not finish next. */
const URGENCY: readonly WorkerProgressState[] = [
  "needsYou",
  "turnEnded",
  "failed",
  "running",
  "waiting",
  "stopped",
  "done",
];

/** The rows, most urgent first. Rows in the same state keep the order the backend gave them. */
export function sortedProgress(
  rows: readonly WorkerProgressRow[],
): WorkerProgressRow[] {
  return [...rows].sort(
    (first, second) =>
      URGENCY.indexOf(first.state) - URGENCY.indexOf(second.state),
  );
}

/** How many workers the thread has in each state. */
export function countProgress(
  rows: readonly WorkerProgressRow[],
): Record<WorkerProgressState, number> {
  const counts: Record<WorkerProgressState, number> = {
    waiting: 0,
    running: 0,
    needsYou: 0,
    turnEnded: 0,
    done: 0,
    failed: 0,
    stopped: 0,
  };
  for (const row of rows) counts[row.state] += 1;
  return counts;
}

/**
 * The rows of several origins as one list, each worker once: a member is one worker, even when two origins name it.
 * The first row for a member is kept, in the order the origins came.
 */
export function mergeProgress(
  groups: readonly (readonly WorkerProgressRow[])[],
): WorkerProgressRow[] {
  const byMember = new Map<string, WorkerProgressRow>();
  for (const group of groups) {
    for (const row of group) {
      if (!byMember.has(row.memberId)) byMember.set(row.memberId, row);
    }
  }
  return [...byMember.values()];
}
