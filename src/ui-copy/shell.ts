export const shellCopy = {
  navigation: {
    label: "Primary navigation",
    projects: "Home",
    remote: "Remote",
    bots: "Bots",
    settings: "Settings",
  },

  rightPanel: {
    browser: {
      tab: "Browser",
      pick: "Browser to show",
      numbered: (n: number) => `Browser ${n}`,
      create: "New browser",
      empty: "Preview your app, read docs or browse the web.",
      inUse: "Open Browser, an agent is using it",
    },
    emulator: {
      tab: "Emulator",
      pick: "Emulator to show",
      add: "Add emulator",
      empty: "Run your Android app beside the conversation.",
      offline: "This emulator is not connected.",
    },
    hide: (name: string) => `Close ${name}`,
    label: "Side panel",
    tabs: "Side panel tabs",
    toggle: "Toggle context panel",
    openSection: (name: string) => `Show ${name}`,
    close: "Close context panel",
    back: "Back to context",
    expand: (name: string) => `Expand ${name}`,
    collapse: (name: string) => `Return ${name} to context panel`,
    chooseCommitFile: "Choose a file from a commit to view its diff.",
    agents: "Agents",
    latestActivity: "Latest activity",
    activityOf: (role: string, text: string) => `${role} ${text}`,
    noPullRequest: "No pull request",
  },

  shortcuts: {
    newTerminal: "New terminal",
    closeTerminal: "Close terminal",
    newWorktree: "New worktree",
    toggleSidebar: "Toggle sidebar",
    openSettings: "Open settings",
    toggleFilesPanel: "Toggle files panel",
  },

  errors: {
    notAGitRepo: (path: string) => `${path} is not a git repository.`,
    generic: "Something went wrong",
  },

  hubOff: "Agent status and CLI tools are off",

  configLoadError: {
    title: "Lynx could not read its settings",
    retry: "Try again",
  },

  quit: {
    title: "Close Lynx?",
    body: (sessions: number) =>
      sessions === 1
        ? "One terminal is still running in the background."
        : `${sessions} terminals are still running in the background.`,
    keep: "Keep them running",
    end: "End them",
    cancel: "Cancel",
  },
} as const;
