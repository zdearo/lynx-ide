import type { HarnessId, TerminalPreset } from "@/bindings";

export interface AgentOption {
  harness: HarnessId;
  label: string;
}

export function agentsOf(presets: readonly TerminalPreset[]): AgentOption[] {
  return presets.flatMap((preset) =>
    preset.harness ? [{ harness: preset.harness, label: preset.label }] : [],
  );
}

/** Roles are still the names used by the orchestration tools. Only label the new node. */
export function nextAgentName(
  label: string,
  members: readonly { role: string }[],
): string {
  const taken = new Set(members.map(({ role }) => role.trim().toLowerCase()));
  let name = label;
  for (let index = 2; taken.has(name.toLowerCase()); index++) {
    name = `${label} ${index}`;
  }
  return name;
}
