import type {
  AppConfig,
  HarnessId,
  LaunchMode,
  TerminalPreset,
} from "@/bindings";

export type { TerminalPreset };

/** The arguments Settings sets for each agent. An agent is in the map when its arguments are on. */
export type LaunchArguments = Partial<Record<HarnessId, string>>;

/** The flag an agent's YOLO mode adds, or null when none is known for it. */
export function yoloFlag(
  presets: readonly TerminalPreset[],
  harness: HarnessId,
): string | null {
  return presets.find((preset) => preset.harness === harness)?.yolo ?? null;
}

/** The presets a new terminal offers: shells always, an agent only while it is on in Settings. */
export function visiblePresets(
  presets: readonly TerminalPreset[],
  on: ReadonlySet<HarnessId>,
): readonly TerminalPreset[] {
  return presets.filter(
    (preset) => preset.harness === null || on.has(preset.harness),
  );
}

/** The config with one agent's arguments turned on with this text, or off when the text is null. */
export function withLaunchArgument(
  config: AppConfig,
  harness: HarnessId,
  text: string | null,
): AppConfig {
  const launchArguments: LaunchArguments = {
    ...config.agents.launchArguments,
  };
  if (text === null) delete launchArguments[harness];
  else launchArguments[harness] = text;
  return { ...config, agents: { ...config.agents, launchArguments } };
}

/** The config with the launch mode set for every agent. */
export function withLaunchMode(config: AppConfig, mode: LaunchMode): AppConfig {
  return { ...config, agents: { ...config.agents, launchMode: mode } };
}
