import {
  CaretDownIcon,
  CaretRightIcon,
  ShieldCheckIcon,
} from "@phosphor-icons/react";
import { useId, useState, type FormEvent } from "react";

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
  ruleHasChanges,
  ruleProblem,
} from "@/bots/mcp-approval/mcp-approval-model";
import { problemText } from "@/bots/mcp-approval/mcp-problem-text";
import { copy } from "@/ui-copy";

const text = copy.bots.mcpApproval;

function summary(rule: McpServerRule) {
  return rule.mode === "tools"
    ? text.selectedCount(rule.tools.length)
    : text.modes[rule.mode];
}

export function McpPolicyEditor({
  rules,
  single,
  discoveredTools,
  saving,
  failed,
  onSave,
}: {
  rules: McpServerRule[];
  single?: boolean;
  discoveredTools?: readonly string[];
  saving: string | null;
  failed: string | null;
  onSave: (server: string, mode: McpRuleMode, tools: string[]) => void;
}) {
  const [selected, setSelected] = useState<string>();
  if (!rules.length)
    return (
      <p
        role="status"
        className="rounded-md bg-card/50 px-3 py-2 text-nested text-muted-foreground"
      >
        {single ? text.serverUnavailable : text.noServers}
      </p>
    );

  return (
    <section
      className="grid min-w-0 gap-2"
      aria-label={text.rulesTitle}
      data-mcp-approval-rules
    >
      {!single && (
        <p className="text-meta text-muted-foreground">{text.rulesHint}</p>
      )}
      <ul className="min-w-0 divide-y divide-border rounded-md border border-border bg-card/50">
        {rules.map((rule) => (
          <RuleRow
            key={rule.server}
            rule={rule}
            single={single}
            expanded={selected === rule.server}
            onToggle={() =>
              setSelected((current) =>
                current === rule.server ? undefined : rule.server,
              )
            }
            saving={saving === rule.server}
            locked={saving !== null}
            failed={failed === rule.server}
            discoveredTools={single ? discoveredTools : undefined}
            onSave={onSave}
          />
        ))}
      </ul>
    </section>
  );
}

function RuleRow({
  rule,
  single,
  expanded,
  onToggle,
  saving,
  locked,
  failed,
  discoveredTools,
  onSave,
}: {
  rule: McpServerRule;
  single?: boolean;
  expanded: boolean;
  onToggle: () => void;
  saving: boolean;
  locked: boolean;
  failed: boolean;
  discoveredTools?: readonly string[];
  onSave: (server: string, mode: McpRuleMode, tools: string[]) => void;
}) {
  const controls = useId();
  return (
    <li className="min-w-0">
      <button
        type="button"
        className="flex w-full min-w-0 items-center gap-2 rounded-md px-3 py-2.5 text-left hover:bg-accent/45 focus-visible:outline-2 focus-visible:outline-ring"
        aria-expanded={expanded}
        aria-controls={controls}
        disabled={locked}
        onClick={onToggle}
      >
        <ShieldCheckIcon
          aria-hidden="true"
          className="size-4 shrink-0 text-muted-foreground"
        />
        <span
          className="min-w-0 flex-1 truncate text-nested font-medium"
          title={single ? text.rulesTitle : rule.server}
        >
          {single ? text.rulesTitle : rule.server}
        </span>
        <span className="shrink-0 text-meta text-muted-foreground">
          {summary(rule)}
        </span>
        {expanded ? (
          <CaretDownIcon
            aria-hidden="true"
            className="size-3 shrink-0 text-muted-foreground"
          />
        ) : (
          <CaretRightIcon
            aria-hidden="true"
            className="size-3 shrink-0 text-muted-foreground"
          />
        )}
      </button>
      <div id={controls} hidden={!expanded}>
        {expanded && (
          <RuleForm
            key={JSON.stringify([rule.mode, rule.tools])}
            rule={rule}
            saving={saving}
            failed={failed}
            discoveredTools={discoveredTools}
            onSave={onSave}
          />
        )}
      </div>
    </li>
  );
}

function RuleForm({
  rule,
  saving,
  failed,
  discoveredTools,
  onSave,
}: {
  rule: McpServerRule;
  saving: boolean;
  failed: boolean;
  discoveredTools?: readonly string[];
  onSave: (server: string, mode: McpRuleMode, tools: string[]) => void;
}) {
  const [mode, setMode] = useState(rule.mode);
  const [toolsText, setToolsText] = useState(rule.tools.join(", "));
  const modeId = useId();
  const toolsId = useId();
  const warningId = useId();
  const tools = parseToolNames(toolsText);
  const problem = ruleProblem(mode, tools);
  const dirty = ruleHasChanges(rule, mode, tools);
  const suggestions = discoveredTools
    ?.filter((tool) => !tools.includes(tool))
    .slice(0, 8);

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (saving || !dirty || problem) return;
    onSave(rule.server, mode, mode === "tools" ? tools : []);
  }

  return (
    <form
      className="grid min-w-0 gap-2.5 border-t border-border px-3 py-3"
      onSubmit={submit}
    >
      <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
        <Label htmlFor={modeId} className="min-w-0 flex-1 text-nested">
          {text.modeLabel}
        </Label>
        <Select
          disabled={saving}
          value={mode}
          onValueChange={(value) => setMode(value as McpRuleMode)}
        >
          <SelectTrigger id={modeId} size="sm" className="max-w-full">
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
        <div className="grid min-w-0 gap-1.5">
          <Label htmlFor={toolsId} className="text-nested">
            {text.toolsLabel}
          </Label>
          <Input
            id={toolsId}
            value={toolsText}
            placeholder={text.toolsHint}
            spellCheck={false}
            disabled={saving}
            aria-invalid={problem !== null}
            aria-describedby={problem ? warningId : undefined}
            onChange={(event) => setToolsText(event.target.value)}
          />
          {!!suggestions?.length && (
            <div
              className="flex min-w-0 flex-wrap items-center gap-1"
              aria-label={text.suggested}
            >
              {suggestions.map((tool) => (
                <Button
                  key={tool}
                  type="button"
                  variant="outline"
                  size="xs"
                  className="max-w-full"
                  disabled={saving}
                  onClick={() => setToolsText([...tools, tool].join(", "))}
                >
                  <span className="truncate" title={tool}>
                    {tool}
                  </span>
                </Button>
              ))}
            </div>
          )}
        </div>
      )}
      {problem && toolsText.length > 0 && (
        <p id={warningId} role="alert" className="text-meta text-destructive">
          {problemText(problem)}
        </p>
      )}
      {failed && (
        <p role="alert" className="text-meta text-destructive">
          {text.saveFailed}
        </p>
      )}
      <div className="flex items-center justify-end gap-2">
        {dirty && (
          <Button
            type="button"
            variant="ghost"
            size="xs"
            disabled={saving}
            onClick={() => {
              setMode(rule.mode);
              setToolsText(rule.tools.join(", "));
            }}
          >
            {text.reset}
          </Button>
        )}
        <Button
          type="submit"
          size="xs"
          disabled={saving || !dirty || problem !== null}
        >
          {saving ? text.saving : text.save}
        </Button>
      </div>
    </form>
  );
}
