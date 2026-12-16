import type { HarnessId } from "@/bindings";
import { AgentBrandIcon } from "@/components/icons/brands/AgentBrandIcon";
import type { AgentOption } from "@/team/agent-options";
import { MemberChoice } from "@/team/MemberChoice";
import { copy } from "@/ui-copy";

const text = copy.team.add;

export function AgentField({
  agents,
  available,
  harness,
  onPick,
  disabled,
}: {
  agents: readonly AgentOption[];
  available: readonly HarnessId[] | null;
  harness: HarnessId | undefined;
  onPick: (harness: HarnessId) => void;
  disabled?: boolean;
}) {
  if (!agents.length)
    return (
      <p role="status" className="text-nested text-muted-foreground">
        {text.agentsLoading}
      </p>
    );
  return (
    <div
      id="team-add-agent"
      className="grid grid-cols-1 gap-2 min-[480px]:grid-cols-2"
    >
      {agents.map((agent) => {
        const found = available?.includes(agent.harness);
        return (
          <MemberChoice
            key={agent.harness}
            icon={<AgentBrandIcon harness={agent.harness} className="size-6" />}
            name={agent.label}
            detail={
              found === undefined
                ? text.checking
                : found
                  ? text.available
                  : text.unavailable
            }
            selected={!!found && agent.harness === harness}
            disabled={disabled || !found}
            onPick={() => onPick(agent.harness)}
          />
        );
      })}
    </div>
  );
}
