export const windowScopeCopy = {
  inWindow: (number: number | undefined, label: string) =>
    number === undefined
      ? `Open in window ${label}`
      : `Open in window ${number}`,
  windowNumber: (number: number) => `W${number}`,
  emptyTitle: "Nothing in this window",
  emptyBody:
    "This window has no content now. Move something here or close the window.",
  paneTabs: "Window contents",
  workspace: "Workspace",
  noWorkspace: "No workspace",
  terminal: "Terminal",
  bot: "Bot",
  project: "Project",
  worktree: "Worktree",
  board: "Board",
  working: "Working",
  idle: "Done or idle",
  emptyColumn: "Nothing here",
  noProjects: "No projects here",
  threads: "Threads",
  loading: "Loading window…",
  closeFailed: "Could not return this window’s content",
  startupTitle: "Could not open this window",
  startupBody: "The window content could not be loaded.",
  startupConfigFailed: "The configuration could not be loaded.",
  retry: "Retry",
};
