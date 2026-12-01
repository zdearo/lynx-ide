import { create } from "zustand";

import {
  commands,
  type AppConfig,
  type ConfigSnapshot,
  type HarnessId,
  type TerminalConfig,
  type UsageConfig,
} from "@/bindings";
import { errorMessage } from "@/lib/error-message";
import { unwrap } from "@/lib/ipc-result";

/** The plans whose limits Lynx reads, in the order the footer shows them. */
export const USAGE_PROVIDERS: HarnessId[] = ["claude", "codex"];

interface ConfigState {
  /** Null until the first snapshot arrives. The app renders nothing before it, so nothing reads a guess. */
  snapshot: ConfigSnapshot | null;
  /** Why the first snapshot did not arrive; the app shows it with a retry. Null while nothing failed. */
  loadError: string | null;
  load: () => Promise<void>;
  /** Saves the whole config; rejects with the backend's reason when it is refused. */
  save: (config: AppConfig) => Promise<void>;
  apply: (snapshot: ConfigSnapshot) => void;
}

export const useConfigStore = create<ConfigState>((set) => ({
  snapshot: null,
  loadError: null,

  async load() {
    try {
      set({ snapshot: await unwrap(commands.getConfig()), loadError: null });
    } catch (error) {
      set({ loadError: errorMessage(error) });
    }
  },

  async save(config) {
    set({ snapshot: await unwrap(commands.updateConfig(config)) });
  },

  apply: (snapshot) => set({ snapshot }),
}));

function loaded(snapshot: ConfigSnapshot | null): AppConfig {
  if (!snapshot) {
    throw new Error("the config is read before its first snapshot");
  }
  return snapshot.config;
}

/** The effective config, for code outside React. Only valid once the app has rendered. */
export function currentConfig(): AppConfig {
  return loaded(useConfigStore.getState().snapshot);
}

/** The effective config. Only valid under the app's render, which waits for the first snapshot. */
export function useConfig(): AppConfig {
  return loaded(useConfigStore((state) => state.snapshot));
}

export function useUsageConfig(): UsageConfig {
  return useConfig().usage;
}

export function useTerminalConfig(): TerminalConfig {
  return useConfig().terminal;
}

/** The terminal settings, for code outside React: the registry of terminals reads them when it makes one. */
export function currentTerminalConfig(): TerminalConfig {
  return currentConfig().terminal;
}

/** "terminal.fontSize: must be between 8 and 32" reads better as "must be between 8 and 32". */
export function friendlyConfigError(message: string): string {
  const separator = message.indexOf(": ");
  return separator === -1 ? message : message.slice(separator + 2);
}
