import { describe, expect, it } from "vitest";

import { stepStateOf, taskStatesOf } from "@/team/team-steps";

describe("stepStateOf", () => {
  const states = taskStatesOf([
    { id: "a", taskState: "done" },
    { id: "b", taskState: "running" },
    { id: "c", taskState: "pending" },
    { id: "d", taskState: "failed" },
  ]);

  it("a member with no task is not a step", () => {
    expect(stepStateOf({ taskState: null, dependsOn: [] }, states)).toBeNull();
  });

  it("a pending task with nothing to wait for is ready", () => {
    expect(stepStateOf({ taskState: "pending", dependsOn: [] }, states)).toBe(
      "ready",
    );
  });

  it("a pending task is ready only when every task it waits for is done", () => {
    expect(
      stepStateOf({ taskState: "pending", dependsOn: ["a"] }, states),
    ).toBe("ready");
    expect(
      stepStateOf({ taskState: "pending", dependsOn: ["a", "b"] }, states),
    ).toBe("blocked");
    expect(
      stepStateOf({ taskState: "pending", dependsOn: ["a", "d"] }, states),
    ).toBe("blocked");
  });

  it("the other task states show as they are", () => {
    expect(stepStateOf({ taskState: "running", dependsOn: [] }, states)).toBe(
      "running",
    );
    expect(stepStateOf({ taskState: "done", dependsOn: [] }, states)).toBe(
      "done",
    );
    expect(stepStateOf({ taskState: "failed", dependsOn: [] }, states)).toBe(
      "failed",
    );
    expect(stepStateOf({ taskState: "cancelled", dependsOn: [] }, states)).toBe(
      "cancelled",
    );
  });
});
