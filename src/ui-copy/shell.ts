export const shellCopy = {
  navigation: {
    label: "Primary navigation",
    projects: "Projects",
    remote: "Remote",
    bots: "Bots",
    settings: "Settings",
  },

  rightPanel: {
    label: "Side panel",
    tabs: "Side panel tabs",
    toggle: "Toggle context panel",
    openSection: (name: string) => `Show ${name}`,
    close: "Close context panel",
    back: "Back to context",
    expand: (name: string) => `Open ${name} in workspace`,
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
