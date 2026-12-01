import { create } from "zustand";

import {
  commands,
  type AgentEntry,
  type HarnessId,
  type TerminalPreset,
} from "@/bindings";
import { unwrap } from "@/lib/ipc-result";

interface AgentCatalogState {
  /** Null until the first load finishes. */
  entries: AgentEntry[] | null;
  /** The new-terminal presets the backend sends: the shell, then each agent. Empty until the first load. */
  presets: TerminalPreset[];
  load: () => Promise<void>;
}

/** The supported agents, what this computer shows about each, and the presets a new terminal offers. */
export const useAgentCatalogStore = create<AgentCatalogState>((set) => ({
  entries: null,
  presets: [],
  async load() {
    const [entries, presets] = await Promise.all([
      unwrap(commands.agentCatalog()),
      commands.agentPresets(),
    ]);
    set({ entries, presets });
  },
}));

/** The presets as they are now, for code outside React. */
export function currentPresets(): readonly TerminalPreset[] {
  return useAgentCatalogStore.getState().presets;
}

/** Agents that are on: their hooks are in place, so Lynx follows them and offers them. */
export function onAgents(
  entries: readonly AgentEntry[] | null,
): Set<HarnessId> {
  return new Set(
    (entries ?? [])
      .filter((entry) => entry.hooks.state === "installed")
      .map((entry) => entry.harness),
  );
}
