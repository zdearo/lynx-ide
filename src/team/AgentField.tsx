import type { HarnessId } from "@/bindings";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { AgentOption } from "@/team/agent-options";
import { copy } from "@/ui-copy";

const text = copy.team.add;

/**
 * The agent picker. Until the presets load there is nothing to list, so it shows a loading line
 * and no select: no list is made here, and no id is shown in place of a name.
 */
export function AgentField({
  agents,
  harness,
  onPick,
}: {
  agents: readonly AgentOption[];
  harness: HarnessId | undefined;
  onPick: (harness: HarnessId) => void;
}) {
  if (agents.length === 0) {
    return (
      <div className="grid gap-1.5">
        <Label>{text.agent}</Label>
        <p className="text-sm text-muted-foreground">{text.agentsLoading}</p>
      </div>
    );
  }
  return (
    <div className="grid gap-1.5">
      <Label htmlFor="team-add-agent">{text.agent}</Label>
      <Select
        value={harness ?? ""}
        onValueChange={(value) => onPick(value as HarnessId)}
      >
        <SelectTrigger id="team-add-agent" className="w-full">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {agents.map((agent) => (
            <SelectItem key={agent.harness} value={agent.harness}>
              {agent.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </div>
  );
}
