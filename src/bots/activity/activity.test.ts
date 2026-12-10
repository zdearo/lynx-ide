import { describe, expect, it } from "vitest";

import { groupOf, groupSteps } from "@/bots/activity/activity-model";
import { originThread } from "@/bots/activity/team-bot-threads";

describe("evidence shown by bot activity", () => {
  it("combines adjacent matching steps without hiding failures or order", () => {
    expect(
      groupSteps({
        steps: [
          { id: 0, kind: "read", state: "finished" },
          { id: 1, kind: "read", state: "finished" },
          { id: 2, kind: "read", state: "failed" },
          { id: 3, kind: "read", state: "finished" },
        ],
      }),
    ).toEqual([
      { id: 0, kind: "read", state: "finished", count: 2 },
      { id: 2, kind: "read", state: "failed", count: 1 },
      { id: 3, kind: "read", state: "finished", count: 1 },
    ]);
  });

  it("keeps a disconnected host or an unreported turn out of completed work", () => {
    expect(groupOf("disconnected")).toBe("waiting");
    expect(groupOf("turnEnded")).toBe("waiting");
    expect(groupOf("unknown")).toBe("waiting");
    expect(groupOf("done")).toBe("closed");
  });

  it("binds a node only to a thread of its own bot, not a channel or a malformed origin", () => {
    expect(originThread("bot:lead:t9", "lead")).toBe("t9");
    expect(originThread("bot:lead:ch-dev", "lead")).toBeNull();
    expect(originThread("bot:other:t9", "lead")).toBeNull();
    expect(originThread("bot:lead:t9:bad", "lead")).toBeNull();
  });
});
