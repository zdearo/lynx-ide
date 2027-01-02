export const remoteCopy = {
  host: "Host",
  actions: "Machine actions",
  addHost: "Add host",
  setup: {
    back: "Back",
    title: "Prepare host",
    description: (alias: string) =>
      `Check and prepare ${alias} for remote development.`,
    checking: "Checking SSH and tools…",
    checkAgain: "Check again",
    checkFailed: "Could not check this host",
    installing: "Installing and checking tools…",
    incomplete: "SSH connected · Setup incomplete",
    ready: "Host ready",
    install: "Install required tools",
    installWithSudo: "Install with sudo",
    packageManager: "Package manager",
    manager: {
      apt: "APT",
      dnf: "DNF",
      yum: "YUM",
      pacman: "Pacman",
      zypper: "Zypper",
      apk: "APK",
    },
    sudoHint:
      "The host will ask for its sudo password in a temporary SSH terminal. Lynx does not save it.",
    sudoPrompt:
      "Wait for the host’s sudo prompt before typing its password. It won’t be echoed.",
    stopInstaller: "Close installer",
    stoppedInstaller:
      "Installer connection closed. Check the host before retrying.",
    pacmanHint:
      "If Pacman cannot download the packages or its database is missing, update Arch manually first. Lynx never performs a partial or full system upgrade.",
    installHint:
      "Installs only the listed missing or outdated tools using the host’s package manager.",
    installFailed:
      "Installation did not finish. Check the package manager on the host, then check again.",
    manualCommand:
      "Run this on the host as an administrator, then check again.",
    manualOther:
      "Install the missing tools with the host’s package manager, then check again.",
    copyCommand: "Copy command",
    copyFailed: "Clipboard unavailable. Select and copy the command instead.",
    toolUnavailable:
      "A tool was found but could not be run. Check it on the host, then check again.",
    done: "Done",
    tools: { git: "Git 2.25+", gh: "GitHub CLI (optional)" },
    requirement: {
      ready: "Ready",
      missing: "Missing",
      outdated: "Update needed",
      unavailable: "Could not run",
    },
  },
  addFirstHost: "Add an SSH host to develop on another machine.",
  hostCheck: "Lynx Server connection",
  serverDirectory: "Server directory",
  serverDirectoryPlaceholder: "/opt/lynx",
  serverDirectoryDescription:
    "Optional absolute path on this host. Lynx tries it when the home and runtime directories cannot run the server.",
  editServerDirectory: "Edit server directory",
  saveServerDirectory: "Save directory",
  hostPhase: {
    connecting: "Connecting",
    connected: "Connected",
    reconnecting: "Reconnecting",
    offline: "Offline",
    unsupported: "Unsupported",
  },
  path: "Remote path",
  pathPlaceholder: "/home/me/projects/web",
  noHosts: "No SSH hosts added",
  load: "Loading…",
  retry: "Retry",
  cancel: "Cancel",
  copied: "Copied",
  terminal: "Terminal",
  preview: "Previews",
  saving: "Saving…",
  openShell: "Connect",
  shellIdle: "Open an SSH shell on this host.",
  shellEnded: "The SSH shell is disconnected.",
  shellTransportExit: (code: number | null) =>
    code === null
      ? "The SSH transport ended. Check the terminal output before reconnecting."
      : `The SSH transport exited with code ${code}. Check the terminal output before reconnecting.`,
  shellPhase: {
    connecting: "Connecting…",
    stopping: "Disconnecting…",
  },
  forward: "Forward port",
  port: "Remote port",
  portHint:
    "Run the dev server on the SSH host first. Lynx forwards the port to this computer only.",
  portPlaceholder: "5173",
  invalidPort: "Enter a port from 1 to 65535.",
  remoteAddress: (port: number) => `Remote port ${port}`,
  noPreviews: "This host has no forwarded ports.",
  previewPhase: {
    starting: "Starting…",
    connecting: "Connecting…",
    ready: "Active",
    stopping: "Closing…",
    disconnected: "Disconnected",
    failed: "Failed",
  },
  previewActions: (port: number) => `Actions for port ${port}`,
  openPreview: "Open in Lynx",
  previewOpenOptions: (port: number) => `Open options for port ${port}`,
  backToPreviews: "Back to previews",
  external: "Open in browser",
  stopPreview: "Close tunnel",
  dismissPreview: "Dismiss",
  retryPreview: "Retry tunnel",
  reconnectPreview: "Reconnect",
  reconnectingPreview: "Reconnecting to the SSH host…",
  previewSshDown: "SSH connection lost",
  previewSshDownBody:
    "Reconnect to continue in this tab without changing its address.",
  previewPageError: "The preview page didn’t load",
  previewPageErrorBody:
    "The SSH tunnel is connected. Check that the server is running on the remote port, then try reloading.",
  worktreePreview: "Preview…",
  worktreePreviewTitle: (name: string) => `Preview ${name}`,
  worktreePreviewBody:
    "Ports open on the SSH host by this worktree’s processes. Opening one loads it in a browser running on that machine, shown here.",
  worktreePreviewLoading: "Looking for open ports…",
  worktreePreviewNone: "No port is open in this worktree.",
  worktreePreviewFailed: "Could not look for open ports",
  worktreePreviewOpen: "Open",
  worktreePreviewRefresh: "Look again",
} as const;
