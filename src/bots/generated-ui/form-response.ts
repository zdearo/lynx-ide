import { copy } from "@/ui-copy";

/** What a Form sends: its title, then one line per field with the values the person chose. */
export interface FormAnswer {
  label: string;
  /** The chosen option(s), or the typed text as one item. Empty when nothing was given. */
  values: string[];
}

export function formResponseText(
  title: string | undefined,
  answers: FormAnswer[],
): string {
  const lines = answers.map((answer) => {
    const value =
      answer.values.length > 0
        ? answer.values.join(", ")
        : copy.bots.generatedUi.noAnswer;
    return `${answer.label}: ${value}`;
  });
  return title ? [title, ...lines].join("\n") : lines.join("\n");
}

/**
 * Runs `task` unless another run holds `gate`. A dropped call returns "busy", so a double click sends
 * once. The gate is a ref in the component, so it holds across renders before React re-renders.
 */
export async function runExclusive<T>(
  gate: { current: boolean },
  task: () => Promise<T>,
): Promise<T | "busy"> {
  if (gate.current) return "busy";
  gate.current = true;
  try {
    return await task();
  } finally {
    gate.current = false;
  }
}
