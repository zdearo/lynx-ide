import type { HarnessId, TerminalPreset } from "@/bindings";

export interface AgentOption {
  harness: HarnessId;
  label: string;
}

/** The agents a member can take, from the presets the backend sent. Empty until they have loaded. */
export function agentsOf(presets: readonly TerminalPreset[]): AgentOption[] {
  return presets.flatMap((preset) =>
    preset.harness ? [{ harness: preset.harness, label: preset.label }] : [],
  );
}
