import { describe, expect, it } from "vitest";

import {
  canDiscard,
  canSave,
  canStartRecording,
  agentReadingNote,
  botChoiceNeeded,
  canStopRecording,
  skillDraftProblem,
  targetBot,
  type SkillDraft,
} from "@/browser/demonstration/recording";

const draft: SkillDraft = {
  name: "open-dashboard",
  description: "Opens the dashboard the person uses",
  body: '1. Open example.com\n2. Click the button "Save"\n',
};

describe("the recording controls", () => {
  it("starts only when nothing is recorded yet", () => {
    expect(canStartRecording("idle")).toBe(true);
    expect(canStartRecording("recording")).toBe(false);
    expect(canStartRecording("draft")).toBe(false);
  });

  it("stops only a running recording", () => {
    expect(canStopRecording("recording")).toBe(true);
    expect(canStopRecording("draft")).toBe(false);
    expect(canStopRecording("idle")).toBe(false);
  });

  it("discards a running recording or a draft, and nothing when idle", () => {
    expect(canDiscard("recording")).toBe(true);
    expect(canDiscard("draft")).toBe(true);
    expect(canDiscard("idle")).toBe(false);
  });

  it("saves only a stopped draft that passes the checks, to a chosen bot", () => {
    expect(canSave("draft", draft, "ada")).toBe(true);
    expect(canSave("recording", draft, "ada")).toBe(false);
    expect(canSave("draft", { ...draft, name: "Open Dashboard" }, "ada")).toBe(
      false,
    );
    expect(canSave("draft", draft, null), "no bot is chosen").toBe(false);
  });
});

describe("the bot a skill goes to", () => {
  it("is the tab's own bot, or the one the person picked for a worktree tab", () => {
    expect(targetBot("ada", null)).toBe("ada");
    expect(targetBot("ada", "grace")).toBe("ada");
    expect(targetBot(null, "grace")).toBe("grace");
    expect(targetBot(null, null)).toBeNull();
    expect(botChoiceNeeded(null)).toBe(true);
    expect(botChoiceNeeded("ada")).toBe(false);
  });

  it("says the agent waits until the person shares the page", () => {
    expect(agentReadingNote(true)).toBe("reads");
    expect(agentReadingNote(false)).toBe("waits");
  });
});

describe("a skill draft", () => {
  it("accepts a plain slug name with a description and steps", () => {
    expect(skillDraftProblem(draft)).toBeNull();
  });

  it("refuses a name that is not a plain slug, the same as the backend", () => {
    for (const name of [
      "../escape",
      "Open Dashboard",
      "",
      "x/y",
      "a".repeat(65),
    ]) {
      expect(skillDraftProblem({ ...draft, name })).toBe("name");
    }
  });

  it("refuses an empty description or one over 1024 characters", () => {
    expect(skillDraftProblem({ ...draft, description: "   " })).toBe(
      "description",
    );
    expect(skillDraftProblem({ ...draft, description: "é".repeat(1025) })).toBe(
      "description",
    );
    expect(
      skillDraftProblem({ ...draft, description: "é".repeat(1024) }),
    ).toBeNull();
  });

  it("refuses empty steps and steps over 64 KB", () => {
    expect(skillDraftProblem({ ...draft, body: "\n" })).toBe("body");
    expect(
      skillDraftProblem({ ...draft, body: "a".repeat(64 * 1024 + 1) }),
    ).toBe("body");
  });
});
