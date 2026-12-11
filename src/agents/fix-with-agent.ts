import { toast } from "sonner";

import {
  agentCommand,
  pickFixAgent,
  promptInstruction,
} from "@/agents/fix-prompts";
import {
  currentPresets,
  onAgents,
  useAgentCatalogStore,
} from "@/agents/agent-catalog-store";
import { commands } from "@/bindings";
import { currentConfig, useConfig } from "@/config/config-store";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";
import { visiblePresets } from "@/agents/agent-presets";
import { launchLine, startTerminal } from "@/terminal/terminal-actions";
import { copy } from "@/ui-copy";

/** Whether an agent that takes a first prompt is on, so the fix buttons have someone to hand it to. */
export function useHasFixAgent(): boolean {
  const entries = useAgentCatalogStore((state) => state.entries);
  const presets = useAgentCatalogStore((state) => state.presets);
  const configured = useConfig().git.commitMessageAgent;
  return (
    pickFixAgent(visiblePresets(presets, onAgents(entries)), configured) !==
    null
  );
}

function presetsOn() {
  const entries = useAgentCatalogStore.getState().entries;
  return visiblePresets(currentPresets(), onAgents(entries));
}

function configuredAgent() {
  return currentConfig().git.commitMessageAgent;
}

/**
 * Saves the prompt to a file and starts an agent in the worktree pointing at it, so a long log
 * never has to travel on the command line. Returns whether an agent was started.
 */
export async function fixWithAgent(
  worktreePath: string,
  prompt: string,
): Promise<boolean> {
  const preset = pickFixAgent(presetsOn(), configuredAgent());
  if (!preset) {
    toast.error(copy.fixWithAi.noAgent);
    return false;
  }
  try {
    // A remote worktree's terminal cannot read this machine's temp folder: the
    // prompt file is written where the agent will run.
    const path = await unwrap(
      commands.prepareAgentPrompt(worktreePath, prompt),
    );
    const command = agentCommand(
      preset,
      await launchLine(preset),
      promptInstruction(path),
      /Windows/.test(navigator.userAgent),
    );
    await startTerminal(worktreePath, command);
    toast.success(copy.fixWithAi.started(preset.label));
    return true;
  } catch (error) {
    toast.error(copy.fixWithAi.failed, { description: errorMessage(error) });
    return false;
  }
}
