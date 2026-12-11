import type { TriggerConfig } from "@/bindings";

const link = "skill://";
const namePattern = /^[a-z0-9-]{1,64}$/;

function withoutOpeningBrackets(word: string) {
  return word.replace(/^[([]+/u, "");
}

export function triggerSkillLinks(instructions: string) {
  const names = new Set<string>();
  for (const word of instructions.split(/\p{White_Space}+/u)) {
    const token = withoutOpeningBrackets(word);
    const reference = /^(?:skill|skil):\/\//u.exec(token);
    if (reference) {
      names.add(token.slice(reference[0].length).replace(/[,.;:!?\])]+$/u, ""));
    }
  }
  return {
    names: [...names],
    invalid: [...names].some((n) => !namePattern.test(n)),
  };
}

export function editableTriggerInstructions(
  config?: Pick<TriggerConfig, "instructions" | "skill">,
) {
  if (!config) return "";
  const { instructions, skill } = config;
  if (!skill || triggerSkillLinks(instructions).names.includes(skill))
    return instructions;
  return [instructions, link + skill].filter(Boolean).join("\n\n");
}

export type SkillCompletion = { start: number; end: number; query: string };

export function skillCompletionAt(
  value: string,
  caret: number,
): SkillCompletion | null {
  const before =
    value.slice(0, caret).match(/[^\p{White_Space}]*$/u)?.[0] ?? "";
  const token = withoutOpeningBrackets(before);
  const match = /^(?:(?:skill|skil):\/\/|\/)([a-z0-9-]*)$/iu.exec(token);
  if (!match) return null;
  const rest = value.slice(caret);
  const suffix = rest.match(/^[a-z0-9-]*/iu)?.[0] ?? "";
  if (rest.slice(suffix.length).startsWith("/")) return null;
  return {
    start: caret - token.length,
    end: caret + suffix.length,
    query: match[1].toLowerCase(),
  };
}

export function insertTriggerSkill(
  value: string,
  completion: SkillCompletion,
  name: string,
) {
  const after = value.slice(completion.end);
  const insertion =
    link +
    name +
    (!after || !/^[\p{White_Space},.;:!?\])]/u.test(after) ? " " : "");
  return {
    value: value.slice(0, completion.start) + insertion + after,
    caret: completion.start + insertion.length,
  };
}
