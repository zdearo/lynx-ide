import { describe, expect, it } from "vitest";

import type { PullRequest } from "@/bindings";
import {
  TEAM_AUTH_WORKTREE,
  TEAM_MEMBERS,
  type TeamMember,
} from "@/team/team-fixtures";
import {
  canActivate,
  emptyMission,
  httpsUrl,
  inboxSignals,
  missionChanged,
  missionMarkdown,
  missionNoteName,
  nextMissionState,
  normalizeMission,
  reviewVerdict,
  type Mission,
  type WorktreeChoice,
} from "./workbench-domain";

const worktree: WorktreeChoice = {
  path: TEAM_AUTH_WORKTREE,
  project: "lynx-ide",
  branch: "feat/auth",
  head: "local",
  isMain: false,
};
const pr: PullRequest = {
  number: 2,
  title: "Rename endpoint",
  url: "https://example.test/pulls/2",
  state: "open",
  isDraft: false,
  review: null,
  headBranch: "feat/auth",
  headSha: "remote",
  baseBranch: "main",
  mergeState: "clean",
  autoMerge: false,
  checks: [],
};
const sample: Mission = {
  id: "12345678-9",
  state: "draft",
  title: "  Delivery",
  worktree: worktree.path,
  objective: " Keep logs ",
  boundary: " Do not change provider ",
  checks: ["No retry", "", "No credential"],
  checked: [],
  updated: 0,
};

describe("Workbench inbox", () => {
  const researcher = TEAM_MEMBERS.find((member) => member.id === "researcher")!;
  const done = TEAM_MEMBERS.find((member) => member.status === "done")!;
  it("prioritizes questions and failed checks over completion, with worktree provenance", () => {
    const evidence = {
      ...pr,
      checks: [{ name: "suite", state: "failed", detailsUrl: null }],
    } as const;
    const result = inboxSignals([worktree], [done, researcher], {
      [worktree.path]: {
        status: "ready",
        pullRequest: { ...evidence, checks: [...evidence.checks] },
      },
    });
    expect(result.map(({ kind }) => kind)).toEqual([
      "decision",
      "failed",
      "done",
    ]);
    expect(result[0]).toMatchObject({
      worktree,
      title: "Researcher",
      detail: "which OAuth lib?",
    });
    expect(inboxSignals([], [researcher], {})).toEqual([]);
  });

  it("keeps a repeated question stable when only its activity clock changes", () => {
    const shifted = {
      ...researcher,
      activity: { ...researcher.activity, at: researcher.activity.at + 100 },
    };
    const id = (member: TeamMember) =>
      inboxSignals([worktree], [member], {})[0].id;
    expect(id(shifted)).toBe(id(researcher));
    expect(id({ ...researcher, question: "new question" })).not.toBe(
      id(researcher),
    );
  });

  it("publishes a new signal when the PR revision changes, not when check order changes", () => {
    const checks = [
      { name: "A", state: "passed", detailsUrl: null },
      { name: "B", state: "failed", detailsUrl: null },
    ] as const;
    const id = (data: PullRequest) =>
      inboxSignals([worktree], [], {
        [worktree.path]: { status: "ready", pullRequest: data },
      })[0].id;
    expect(id({ ...pr, checks: [...checks].reverse() })).toBe(
      id({ ...pr, checks: [...checks] }),
    );
    expect(id({ ...pr, headSha: "another", checks: [...checks] })).not.toBe(
      id({ ...pr, checks: [...checks] }),
    );
  });
});

describe("Workbench review", () => {
  const check = (state: PullRequest["checks"][number]["state"]) => ({
    name: "CI",
    detailsUrl: null,
    state,
  });
  it("keeps build failure, conflict, pending and human review distinct", () => {
    expect(
      reviewVerdict({
        ...pr,
        mergeState: "conflicting",
        checks: [check("failed")],
      }),
    ).toBe("conflicts");
    expect(
      reviewVerdict({ ...pr, checks: [check("pending"), check("failed")] }),
    ).toBe("failure");
    expect(reviewVerdict({ ...pr, isDraft: true })).toBe("draft");
    expect(reviewVerdict({ ...pr, checks: [check("pending")] })).toBe(
      "waiting",
    );
    expect(
      reviewVerdict({
        ...pr,
        review: "reviewRequired",
        checks: [check("passed")],
      }),
    ).toBe("review");
    expect(reviewVerdict({ ...pr, checks: [check("skipped")] })).toBe(
      "unverified",
    );
    expect(reviewVerdict({ ...pr, checks: [check("passed")] })).toBe("passing");
  });

  it("does not open command URIs or plaintext HTTP links", () => {
    expect(httpsUrl("javascript:discardWorktree()")).toBeNull();
    expect(httpsUrl("/diff")).toBeNull();
    expect(httpsUrl("http://example.test")).toBeNull();
    expect(httpsUrl("https://example.test/pr")).toBe("https://example.test/pr");
  });
});

describe("Workbench missions", () => {
  it("requires an actual worktree and nonempty boundaries and acceptance", () => {
    expect(canActivate(sample, [worktree])).toBe(true);
    expect(canActivate(sample, [])).toBe(false);
    expect(canActivate({ ...sample, boundary: "   " }, [worktree])).toBe(false);
    expect(canActivate({ ...sample, checks: [" ", ""] }, [worktree])).toBe(
      false,
    );
    expect(canActivate(emptyMission(worktree.path), [worktree])).toBe(false);
  });

  it("normalizes user fields and tests structural changes", () => {
    const normalized = normalizeMission(sample);
    expect(normalized).toMatchObject({
      title: "Delivery",
      objective: "Keep logs",
      checks: ["No retry", "No credential"],
    });
    expect(missionChanged(normalized, sample)).toBe(false);
    expect(missionChanged(normalized, { ...sample, worktree: "/other" })).toBe(
      true,
    );
  });

  it("only completes an active mission after all checks pass", () => {
    expect(nextMissionState(sample, "complete")).toBeNull();
    const active = nextMissionState(
      { ...sample, ...normalizeMission(sample) },
      "active",
    )!;
    expect(nextMissionState(active, "active")).toBeNull();
    expect(
      nextMissionState({ ...active, checked: [0] }, "complete"),
    ).toBeNull();
    expect(
      nextMissionState({ ...active, checked: [1, 0] }, "complete")?.state,
    ).toBe("complete");
  });

  it("builds deterministic Markdown and keeps the note identity after publication", () => {
    const normalized = { ...sample, ...normalizeMission(sample), checked: [0] };
    expect(missionMarkdown(normalized)).toContain(
      "- [x] No retry\n- [ ] No credential",
    );
    expect(missionNoteName(normalized)).toBe("Mission 12345678 · Delivery");
    expect(
      missionNoteName({
        ...sample,
        publication: { name: "first title", body: "body" },
      }),
    ).toBe("first title");
  });
});
