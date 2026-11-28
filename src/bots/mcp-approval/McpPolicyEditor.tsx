import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  type McpRuleMode,
  type McpServerRule,
  parseToolNames,
  ruleProblem,
} from "@/bots/mcp-approval/mcp-approval-model";
import { problemText } from "@/bots/mcp-approval/mcp-problem-text";
import { copy } from "@/ui-copy";

/**
 * The approval rule of each server of one bot. A choice that is not saved yet is a draft, and the app's
 * answer replaces it: a row is keyed by its saved rule, so a draft never outlives the rule it started from.
 * A rule the app would refuse is named before anything is sent.
 */
export function McpPolicyEditor({
  rules,
  unreadable,
  saving,
  failed,
  onSave,
}: {
  rules: McpServerRule[];
  /** The rules file cannot be read: no rule can be changed until it is fixed. */
  unreadable: boolean;
  /** The server whose rule is being saved, if any. */
  saving: string | null;
  /** The server whose last save failed, if any. */
  failed: string | null;
  onSave: (server: string, mode: McpRuleMode, tools: string[]) => void;
}) {
  const text = copy.bots.mcpApproval;
  if (unreadable) {
    return (
      <p role="alert" className="text-ui text-muted-foreground">
        {text.unreadable}
      </p>
    );
  }
  if (rules.length === 0) {
    return <p className="text-ui text-muted-foreground">{text.noServers}</p>;
  }
  return (
    <div className="grid gap-3">
      <p className="text-meta text-muted-foreground">{text.rulesHint}</p>
      {rules.map((rule) => (
        <RuleRow
          key={`${rule.server}:${rule.mode}:${rule.tools.join(",")}`}
          rule={rule}
          saving={saving === rule.server}
          failed={failed === rule.server}
          onSave={onSave}
        />
      ))}
    </div>
  );
}

function RuleRow({
  rule,
  saving,
  failed,
  onSave,
}: {
  rule: McpServerRule;
  saving: boolean;
  failed: boolean;
  onSave: (server: string, mode: McpRuleMode, tools: string[]) => void;
}) {
  const text = copy.bots.mcpApproval;
  const [mode, setMode] = useState<McpRuleMode>(rule.mode);
  const [toolsText, setToolsText] = useState(rule.tools.join(", "));
  const tools = parseToolNames(toolsText);
  const problem = ruleProblem(mode, tools);
  const selectId = `mcp-rule-mode-${rule.server}`;
  const toolsId = `mcp-rule-tools-${rule.server}`;
  return (
    <div className="grid gap-2 rounded-md border border-border p-3">
      <p className="font-mono text-ui break-all">{rule.server}</p>
      <div className="grid gap-1">
        <Label htmlFor={selectId}>{text.rulesTitle}</Label>
        <Select
          value={mode}
          onValueChange={(value) => setMode(value as McpRuleMode)}
        >
          <SelectTrigger id={selectId} className="w-full">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="none">{text.modes.none}</SelectItem>
            <SelectItem value="all">{text.modes.all}</SelectItem>
            <SelectItem value="tools">{text.modes.tools}</SelectItem>
          </SelectContent>
        </Select>
      </div>
      {mode === "tools" && (
        <div className="grid gap-1">
          <Label htmlFor={toolsId}>{text.toolsLabel}</Label>
          <Input
            id={toolsId}
            value={toolsText}
            placeholder={text.toolsHint}
            aria-invalid={problem !== null}
            onChange={(event) => setToolsText(event.target.value)}
          />
        </div>
      )}
      {problem && (
        <p role="alert" className="text-meta text-destructive">
          {problemText(problem)}
        </p>
      )}
      {failed && (
        <p role="alert" className="text-meta text-destructive">
          {text.saveFailed}
        </p>
      )}
      <div>
        <Button
          size="sm"
          disabled={saving || problem !== null}
          onClick={() => onSave(rule.server, mode, tools)}
        >
          {text.save}
        </Button>
      </div>
    </div>
  );
}
