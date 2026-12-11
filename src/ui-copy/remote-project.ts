export const remoteProjectCopy = {
  import: "Open from a remote host",
  importHint:
    "Register a Git checkout that already exists on another computer.",
  clone: "Clone on a remote host",
  cloneHint: "Download a Git repository using the remote host’s own access.",
  remoteHost: "SSH host",
  chooseHost: "Choose SSH host",
  noHosts: "Add an SSH host in Remote first.",
  where: "Run on",
  local: "This computer",
  repositoryUrl: "Git URL",
  urlPlaceholder: "https://github.com/example/project.git",
  worktreeDescription:
    "Prepares the repository on the SSH host and creates the worktree in the background.",
  baseHint: "Uses a published Git base. Lynx never pushes local changes.",
  preparing: "Preparing…",
  failed: "Could not prepare",
  forgetSshWorktree: "Forget SSH worktree",
  forgetWorktreeTitle: (label: string) => `Forget ${label}?`,
  forgetWorktreeBody:
    "The worktree and its branch stay on the SSH host. Close its SSH terminals before removing the shortcut.",
  forgetWorktree: "Forget worktree",
  back: "Back",
  remoteLocation: (host: string) => `SSH · ${host}`,
} as const;
