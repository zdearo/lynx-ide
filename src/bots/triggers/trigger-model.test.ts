import { describe, expect, it } from "vitest";

import type { TriggerSource } from "@/bindings";

import {
  allowsBranch,
  allowsPrFilters,
  blankTrigger,
  eventOptions,
  GITHUB_EVENTS,
  normalizeTrigger,
  PR_EVENTS,
  selectSource,
  threadFromRun,
  triggerTooLong,
} from "@/bots/triggers/trigger-model";

const source = (kind: TriggerSource["kind"]): TriggerSource => ({
  id: kind,
  label: "Fixture",
  kind,
  active: true,
});

describe("bot trigger draft", () => {
  it("offers only events from a source that can actually run a trigger", () => {
    expect(eventOptions(source("githubEvents"))).toEqual(GITHUB_EVENTS);
    expect(eventOptions(source("github"))).toEqual([]);
    expect(eventOptions(source("generic"))).toEqual(["webhook.received"]);
    expect(eventOptions(undefined)).toEqual([]);
  });

  it("does not carry event filters from GitHub into a signed webhook", () => {
    const changed = selectSource(
      {
        ...blankTrigger(),
        sourceId: "github",
        events: ["github.pull_request.opened"],
        targetBranch: "stable",
        label: "test",
        ignoreDrafts: true,
        allowPublish: true,
        checkProfile: "verify",
      },
      source("generic"),
    );
    expect(changed).toMatchObject({
      sourceId: "generic",
      events: ["webhook.received"],
      targetBranch: null,
      label: null,
      ignoreDrafts: false,
      allowPublish: false,
      checkProfile: null,
    });
  });

  it("keeps branch but not PR labels or draft matching on mixed PR/workflow runs", () => {
    expect(allowsBranch(GITHUB_EVENTS)).toBe(true);
    expect(allowsPrFilters(PR_EVENTS)).toBe(true);
    expect(allowsPrFilters(GITHUB_EVENTS)).toBe(false);
    expect(
      normalizeTrigger({
        ...blankTrigger(),
        name: " Verify CI ",
        events: [
          "github.workflow_run.failed",
          "github.pull_request.opened",
          "github.workflow_run.failed",
        ],
        targetBranch: " stable ",
        label: " review ",
        ignoreDrafts: true,
        instructions: " Summarize what happened. ",
        skill: "ci-summary",
      }),
    ).toMatchObject({
      name: "Verify CI",
      events: ["github.workflow_run.failed", "github.pull_request.opened"],
      targetBranch: "stable",
      label: null,
      ignoreDrafts: false,
      instructions: "Summarize what happened.",
      skill: "ci-summary",
    });
  });

  it("has no filter controls or forwarded values for a custom webhook", () => {
    expect(allowsBranch(["webhook.received"])).toBe(false);
    expect(allowsPrFilters(["webhook.received"])).toBe(false);
    expect(
      normalizeTrigger({
        ...blankTrigger(),
        events: ["webhook.received"],
        targetBranch: "main",
        label: "ready",
        ignoreDrafts: true,
      }),
    ).toMatchObject({ targetBranch: null, label: null, ignoreDrafts: false });
  });

  it("only carries explicitly opted-in capabilities when every event is a pull request", () => {
    const blank = blankTrigger();
    expect(blank.allowPublish).toBe(false);
    expect(blank.checkProfile).toBeNull();
    const configured = {
      ...blank,
      events: [...PR_EVENTS],
      allowPublish: true,
      checkProfile: " isolated-checks ",
    };
    expect(normalizeTrigger(configured)).toMatchObject({
      allowPublish: true,
      checkProfile: "isolated-checks",
    });
    expect(
      normalizeTrigger({ ...configured, events: [...GITHUB_EVENTS] }),
    ).toMatchObject({
      allowPublish: false,
      checkProfile: null,
    });
    expect(
      triggerTooLong({ ...configured, checkProfile: "ç".repeat(33) }),
    ).toBe(true);
  });

  it("opens only a direct conversation belonging to the same bot", () => {
    expect(threadFromRun("owner", "bot:owner:thread")).toBe("thread");
    expect(threadFromRun("owner", "bot:owner:")).toBeNull();
    expect(threadFromRun("owner", "bot:owner:x:y")).toBeNull();
    expect(threadFromRun("owner", "bot:other:thread")).toBeNull();
    expect(threadFromRun("own", "bot:owner:thread")).toBeNull();
    expect(threadFromRun("owner", "channel:owner")).toBeNull();
  });
});
