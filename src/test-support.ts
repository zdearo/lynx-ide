import type {
  AppConfig,
  ConfigSnapshot,
  IpcError,
  TerminalInfo,
  WorktreeInfo,
} from "@/bindings";

export const ok = <T>(data: T) => ({ status: "ok" as const, data });

export const failure = (kind: IpcError["kind"], message: string) => ({
  status: "error" as const,
  error: { kind, message },
});

export function worktree(
  path: string,
  overrides: Partial<WorktreeInfo> = {},
): WorktreeInfo {
  const name = path.split("/").at(-1) ?? path;
  return {
    path,
    name,
    branch: name,
    head: "abc1234def",
    baseRef: null,
    isMain: false,
    locked: false,
    prunable: false,
    ...overrides,
  };
}

export function session(
  id: string,
  worktreePath: string,
  overrides: Partial<TerminalInfo> = {},
): TerminalInfo {
  return {
    id,
    worktreePath,
    command: null,
    shell: "zsh",
    running: true,
    hibernated: false,
    exitCode: null,
    startedAt: 1_800_000_000,
    harness: null,
    agentStatus: null,
    restorable: false,
    title: null,
    ...overrides,
  };
}

/**
 * Every setting at its default, as the backend writes them for an empty file. Tests start from it and
 * change what they need. The app never keeps a copy: it reads the defaults from the snapshot.
 */
export const TEST_CONFIG: AppConfig = {
  terminal: {
    fontFamily: null,
    fontSize: 13,
    shell: null,
    scrollback: 5000,
    copyOnSelect: false,
    ptyDaemon: false,
    bell: "visual",
    macOptionIsMeta: false,
    closeOnExit: false,
    confirmClose: false,
    colorScheme: "default",
    textColorScheme: null,
  },
  worktrees: { directory: null },
  agents: { launchMode: "manual", launchArguments: {} },
  layout: { mode: "canvas" },
  notifications: { onDone: true, onNeedsYou: true, onUpdate: true },
  updates: { checkAutomatically: true },
  performance: { enabled: false },
  bots: {
    chatgpt: { enabled: false },
    decider: { enabled: false },
    memory: { capture: true },
  },
  browser: {
    agentAccess: "full",
    allowedSites: [],
    agentEvaluate: false,
    agentUpload: false,
    agentDownload: false,
  },
  usage: {
    visible: true,
    providers: ["claude", "codex"],
    showNames: true,
    display: "used",
    layout: "compact",
    warnAt: 75,
    criticalAt: 90,
  },
  git: {
    commitMessageAgent: "auto",
    commitMessageStyle: "conventional",
    commitMessageInstructions: null,
  },
  orchestration: { enabled: false, releaseFinishedWorkers: true },
};

export function configSnapshot(
  config: AppConfig = TEST_CONFIG,
): ConfigSnapshot {
  return {
    config,
    defaults: TEST_CONFIG,
    issues: [],
    path: "/home/dev/.lynx/config.json",
    fileExists: true,
    fileBroken: false,
  };
}
