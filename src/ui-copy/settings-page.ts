/** The full-window settings shell; labels for the existing controls stay in settings.ts. */
export const settingsPageCopy = {
  back: "Back to workspace",
  global: "Global settings",
  globalHint: "Applies to this installation of Lynx",
  search: "Search settings",
  searchPlaceholder: "Search settings…",
  searchResults: "Search results",
  searchResultsFor: (query: string) => `Settings matching “${query}”`,
  noResults: "No settings match this search.",
  searchExamples: "Try “font size”, “shell”, or “worktrees folder”.",
  clearSearch: "Clear search",
  navigate: "Navigate",
  open: "Open",
  clear: "Clear",
  enabled: "On",
  disabled: "Off",
  customPath: "Custom path",
  defaultPath: "Default location",
  unrestricted: "No restrictions",
  sites: (count: number) => (count === 1 ? "1 site" : `${count} sites`),
  workspace: "Workspace",
  application: "Application",
  common: "Common settings",
  attention: "Needs attention",
  ready: "Nothing needs attention right now.",
  installed: (version: string) => `Lynx ${version}`,
  local: "Local configuration",
  configDescription:
    "Lynx reads these preferences from a file on this computer. Open it in your editor or copy its path.",
  copyPath: "Copy path",
  copied: "Config path copied",
  copyFailed: "Could not copy the config path",
  sections: {
    overview: {
      label: "Overview",
      description: "Useful shortcuts and anything that needs your attention.",
    },
    terminal: {
      label: "Terminal",
      description: "Personalize how terminals look and behave inside Lynx.",
    },
    projects: {
      label: "Projects",
      description: "Choose where worktrees live and how Lynx helps you commit.",
    },
    agents: {
      label: "Agents & Team",
      description: "Set up local coding agents, plan limits and Team behavior.",
    },
    shapes: {
      label: "Bot avatars",
      description: "Try a look, and make shapes, moods and colors of your own.",
    },
    bots: {
      label: "Bots & accounts",
      description: "Manage providers for the bots you chat with in Lynx.",
    },
    machines: {
      label: "Machines",
      description: "Work on other machines over SSH.",
    },
    connections: {
      label: "Connections",
      description:
        "Connect apps once. Decide what each bot can use in its Connections panel.",
    },
    browser: {
      label: "Browser & access",
      description:
        "Manage the browser engine and decide how agents may use it.",
    },
    system: {
      label: "System",
      description:
        "Manage desktop notifications for this installation of Lynx.",
    },
    advanced: {
      label: "Advanced",
      description: "Find the configuration file for this installation.",
    },
    updates: {
      label: "Updates",
      description: "Check for new versions and update this installation.",
    },
  },
  tabs: { team: "Team", permissions: "Permissions" },
  browser: {
    accessGroup: "Agent permissions",
    fullTitle: "Allow full browser control?",
    fullDescription:
      "Enabled agents will be able to click, type and submit forms on allowed sites. Continue only if you want to grant that access to every enabled agent.",
    fullConfirm: "Allow full control",
    fullCancel: "Cancel",
    fullFailed: "Could not change browser access",
  },
  notificationGroup: "Desktop notifications",
} as const;
