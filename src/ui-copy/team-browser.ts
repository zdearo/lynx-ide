export const teamBrowserCopy = {
  teamBrowser: {
    newBrowser: "New browser",
    createFailed: "Could not create a browser",
    untitled: "New browser",
    nodeLabel: (title: string) => `Browser ${title}`,
    minimize: (title: string) => `Minimize ${title}`,
    restore: (title: string) => `Restore ${title}`,
    focus: (title: string) => `Focus ${title}`,
    exitFocus: "Exit browser focus",
    agentTab: "Agent's tab",
    ownedBy: (role: string) => `Owned by ${role}`,
    sharedWith: (roles: string) => `Shared with ${roles}`,
    hidden: "Browser hidden",
    resize: "Resize browser",
    searchKind: "Browser",
    searchPlaceholder: "Agent, shell, note, browser or emulator",
  },
} as const;
