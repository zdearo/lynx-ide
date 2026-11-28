import type { TaskState } from "@/bindings";

/** Where a step stands on the map. Only a member with a task is a step. */
export type StepState =
  "ready" | "running" | "blocked" | "done" | "failed" | "cancelled";

/** Each member's task state by id, for the steps a step waits for. */
export function taskStatesOf(
  members: readonly { id: string; taskState: TaskState | null }[],
): Map<string, TaskState | null> {
  return new Map(members.map((member) => [member.id, member.taskState]));
}

/**
 * The state of a step. A pending task is ready once every task it waits for is done, and blocked until then; every
 * other task state shows as it is. A member with no task is not a step, so it has no state.
 */
export function stepStateOf(
  step: { taskState: TaskState | null; dependsOn: readonly string[] },
  taskStates: ReadonlyMap<string, TaskState | null>,
): StepState | null {
  switch (step.taskState) {
    case null:
      return null;
    case "pending":
      return step.dependsOn.every((id) => taskStates.get(id) === "done")
        ? "ready"
        : "blocked";
    case "running":
      return "running";
    case "done":
      return "done";
    case "failed":
      return "failed";
    case "cancelled":
      return "cancelled";
  }
}
