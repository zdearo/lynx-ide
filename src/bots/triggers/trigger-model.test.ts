import { describe, expect, it } from "vitest";

import type { TriggerSource } from "@/bindings";

import {
  allowsBranch,
  allowsPrFilters,
  blankTrigger,
  eventOptions,
  GITHUB_EVENTS,
  initialTriggerProvider,
  normalizeTrigger,
  PR_EVENTS,
  selectSource,
  selectTriggerProvider,
  sourceChoiceName,
  sourcesForProvider,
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

  it("groups selectable sources by type and ignores CI-alert-only connections", () => {
    const git = source("githubEvents");
    const webhook = source("generic");
    const ciOnly = source("github");
    const rows = [git, webhook, ciOnly];
    expect(sourcesForProvider(rows, "githubEvents")).toEqual([git]);
    expect(sourcesForProvider(rows, "generic")).toEqual([webhook]);
    expect(sourcesForProvider(rows, undefined)).toEqual([]);
    expect(initialTriggerProvider(undefined, rows)).toBeUndefined();
    expect(initialTriggerProvider(undefined, [webhook, ciOnly])).toBe(
      "generic",
    );
    expect(initialTriggerProvider(undefined, [ciOnly])).toBeUndefined();
  });

  it("automatically uses the only source, including a paused one, but not the first of several", () => {
    const webhook = { ...source("generic"), active: false };
    const rows = [source("githubEvents"), webhook];
    expect(
      selectTriggerProvider(blankTrigger(), rows, "generic"),
    ).toMatchObject({
      sourceId: webhook.id,
      events: ["webhook.received"],
    });
    expect(selectTriggerProvider(blankTrigger(), [], "generic")).toMatchObject({
      sourceId: "",
      events: [],
    });
    const two = [...rows, { ...webhook, id: "also-generic", active: true }];
    expect(selectTriggerProvider(blankTrigger(), two, "generic")).toMatchObject(
      {
        sourceId: "",
        events: [],
      },
    );
  });

  it("preserves existing exact selections and recognizes disconnected rules", () => {
    const config = {
      ...blankTrigger(),
      sourceId: "older-github",
      events: ["github.pull_request.opened"] as [(typeof PR_EVENTS)[0]],
      targetBranch: "stable",
      label: "ready",
      allowPublish: true,
    };
    const rows = [source("generic"), source("githubEvents")];
    expect(initialTriggerProvider(config, rows)).toBe("githubEvents");
    expect(config.sourceId).toBe("older-github");
    const exact = [...rows, { ...source("githubEvents"), id: config.sourceId }];
    expect(selectTriggerProvider(config, exact, "githubEvents")).toBe(config);
    expect(selectTriggerProvider(config, exact, "generic")).toMatchObject({
      sourceId: "generic",
      events: ["webhook.received"],
      targetBranch: null,
      label: null,
      allowPublish: false,
    });
    expect(
      initialTriggerProvider({ ...config, events: ["webhook.received"] }, rows),
    ).toBe("generic");
  });

  it("distinguishes same-named sources without showing a full webhook URL", () => {
    const a = { ...source("generic"), id: "aa00000001" };
    const b = { ...source("generic"), id: "bb00000002", active: false };
    expect(sourceChoiceName(a, [a])).toBe("Fixture");
    expect(sourceChoiceName(a, [a, b])).toBe("Fixture · …00000001");
    expect(sourceChoiceName(b, [a, b])).toBe(
      "Fixture · …00000002 · Source paused",
    );
    expect(sourceChoiceName(a, [a, { ...b, id: "bb00000001" }])).toBe(
      "Fixture · aa00000001",
    );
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

  it("never forwards GitHub filter values for a custom webhook", () => {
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

  it("keeps webhook data selection on that webhook only", () => {
    const selected = {
      ...blankTrigger(),
      sourceId: "generic",
      events: ["webhook.received"] as const,
      webhookPayload: {
        filters: [],
        contextPaths: ["/deploy/service"],
      },
    };
    const config = { ...selected, events: [...selected.events] };
    expect(normalizeTrigger(config).webhookPayload).toEqual(
      selected.webhookPayload,
    );
    expect(
      normalizeTrigger({ ...config, events: [...PR_EVENTS] }).webhookPayload,
    ).toBeNull();
    expect(
      selectSource(config, { ...source("generic"), id: "another" })
        .webhookPayload,
    ).toBeNull();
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
