/** A call a bot waits on, as the app sends it to the screen of the conversation it came from. */
export interface McpApprovalView {
  /** Names the request: the conversation, the connection, the tool and the exact arguments. */
  id: string;
  server: string;
  tool: string;
  /** Where the server is reached: its command, or its address. Never its secrets. */
  target: string;
  /** The short form of the connection's identity, to compare with what the person expects. */
  fingerprint: string;
  /** The exact arguments the approval would run, as JSON text. */
  argumentsText: string;
}

export type McpRuleMode = "none" | "all" | "tools";

/** One server of a bot with its rule. */
export interface McpServerRule {
  server: string;
  mode: McpRuleMode;
  tools: string[];
}

/** What is wrong with a rule the person is about to save. */
export type McpRuleProblem =
  | { kind: "noTools" }
  | { kind: "tooMany" }
  | { kind: "invalid"; names: string[] };

/** The most tools one rule names. The app refuses more, so the screen says so first. */
export const MAX_RULE_TOOLS = 64;

/** The same names the app accepts: letters, digits, dashes, underscores and dots, up to 128 characters. */
const TOOL_NAME = /^[A-Za-z0-9_.-]{1,128}$/;

/** Splits what the person typed into tool names, in the order typed, without repeats. */
export function parseToolNames(text: string): string[] {
  const names = text.split(/[\s,]+/).filter((name) => name.length > 0);
  return [...new Set(names)];
}

/** What is wrong with a rule's tools for its mode, or null when the rule can be saved. */
export function ruleProblem(
  mode: McpRuleMode,
  tools: readonly string[],
): McpRuleProblem | null {
  if (mode !== "tools") {
    return null;
  }
  if (tools.length === 0) {
    return { kind: "noTools" };
  }
  if (tools.length > MAX_RULE_TOOLS) {
    return { kind: "tooMany" };
  }
  const invalid = tools.filter((tool) => !TOOL_NAME.test(tool));
  return invalid.length > 0 ? { kind: "invalid", names: invalid } : null;
}

/** A different order is not a policy change; the store treats tool names as a set. */
export function ruleHasChanges(
  saved: McpServerRule,
  mode: McpRuleMode,
  names: readonly string[],
): boolean {
  if (saved.mode !== mode) return true;
  if (mode !== "tools") return false;
  const previous = new Set(saved.tools);
  return (
    names.length !== previous.size || names.some((name) => !previous.has(name))
  );
}

/**
 * Whether an answer may be sent for a request now. A request answered twice is refused by the app, so the
 * screen sends one answer at a time: a second click on the same request waits for the first to settle.
 */
export function canAnswer(inFlight: ReadonlySet<string>, id: string): boolean {
  return !inFlight.has(id);
}

/**
 * The requests still waiting once one is answered. The screen removes an answered request only after the
 * app accepts the answer, and a refresh always replaces the list, so a late reply never brings back a
 * request that was already answered.
 */
export function withoutAnswered(
  waiting: readonly McpApprovalView[],
  answeredId: string,
): McpApprovalView[] {
  return waiting.filter((request) => request.id !== answeredId);
}
