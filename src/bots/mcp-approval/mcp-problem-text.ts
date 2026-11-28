import type { McpRuleProblem } from "@/bots/mcp-approval/mcp-approval-model";
import { copy } from "@/ui-copy";

/** What a rule the person is about to save is missing, in words. */
export function problemText(problem: McpRuleProblem): string {
  const text = copy.bots.mcpApproval.problems;
  switch (problem.kind) {
    case "noTools":
      return text.noTools;
    case "tooMany":
      return text.tooMany;
    case "invalid":
      return text.invalid(problem.names.join(", "));
  }
}
