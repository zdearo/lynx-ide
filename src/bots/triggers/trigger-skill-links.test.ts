import { describe, expect, it } from "vitest";
import {
  editableTriggerInstructions,
  insertTriggerSkill,
  skillCompletionAt,
  triggerSkillLinks,
} from "./trigger-skill-links";

describe("trigger skill links", () => {
  it("keeps ordinary URLs and paths as prose and recognizes standalone links", () => {
    expect(
      triggerSkillLinks(
        "See https://example.com/skill://wrong and /tmp/triage. Use (skill://one), [skill://two]. skil://one!",
      ),
    ).toEqual({
      names: ["one", "two"],
      invalid: false,
    });
  });

  it("reports incomplete and path-like references instead of treating them as skills", () => {
    for (const value of [
      "skill://",
      "skill:// /triage",
      "skill://one/two",
      "skill://UPPER",
    ]) {
      expect(triggerSkillLinks(value).invalid).toBe(true);
    }
  });

  it("shows legacy skills inline without rewriting or duplicating existing instructions", () => {
    expect(
      editableTriggerInstructions({
        instructions: "First check status.",
        skill: "incident-triage",
      }),
    ).toBe("First check status.\n\nskill://incident-triage");
    expect(
      editableTriggerInstructions({
        instructions: "skill://incident-triage",
        skill: "incident-triage",
      }),
    ).toBe("skill://incident-triage");
    expect(
      editableTriggerInstructions({
        instructions: "Just report.",
        skill: null,
      }),
    ).toBe("Just report.");
  });

  it("opens completion on slash or either spelling at a token boundary", () => {
    expect(skillCompletionAt("Use /", 5)).toEqual({
      start: 4,
      end: 5,
      query: "",
    });
    expect(skillCompletionAt("skill://tri", 11)?.query).toBe("tri");
    expect(skillCompletionAt("skil://tri", 10)?.query).toBe("tri");
    expect(skillCompletionAt("https://e.org/", 14)).toBeNull();
    expect(skillCompletionAt("/tmp/files", 4)).toBeNull();
    expect(skillCompletionAt("Use skill://one", 3)).toBeNull();
  });

  it("replaces the current word at the caret and preserves the rest of the prompt", () => {
    const value = "Use (skill://wrong), then report.";
    const completion = skillCompletionAt(value, 15);
    expect(completion).not.toBeNull();
    if (!completion) return;
    const result = insertTriggerSkill(value, completion, "triage");
    expect(result.value).toBe("Use (skill://triage), then report.");
    expect(result.value.slice(result.caret)).toBe("), then report.");
  });
});
