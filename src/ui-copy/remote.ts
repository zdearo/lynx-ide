export const remoteCopy = {
  title: "Remote",
  hosts: "Hosts",
  host: "Host",
  showHosts: "Show hosts",
  hideHosts: "Hide hosts",
  actions: "Remote actions",
  hostName: "Display name",
  hostNamePlaceholder: "Gaming PC",
  alias: "SSH alias",
  aliasPlaceholder: "gaming-pc",
  addHost: "Add host",
  setup: {
    step: (step: 1 | 2) => `Step ${step} of 2`,
    continue: "Continue",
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
    tmuxUnavailable:
      "tmux was found but could not start a private test session. Check its installation and the host’s temporary directory, then check again.",
    toolUnavailable:
      "A tool was found but could not be run. Check it on the host, then check again.",
    done: "Done",
    tools: { tmux: "tmux 3.3+", git: "Git 2.25+", python3: "Python 3.9+" },
    requirement: {
      ready: "Ready",
      missing: "Missing",
      outdated: "Update needed",
      unavailable: "Could not run",
    },
  },
  hostExample:
    "Use a trusted host from your SSH config. Lynx uses your existing SSH key and does not ask for passwords.",
  addFirstHost: "Add an SSH host to develop on another machine.",
  removeHost: "Forget host",
  removeHostTitle: "Forget this SSH host?",
  removeHostOnlyDescription:
    "Lynx forgets this host and disconnects its shell and tunnels. Files and shell sessions on the host are not deleted.",
  hostHasProjects: "Remove this host’s shortcuts in Projects first.",
  checkHost: "Check connection",
  hostCheck: "Last SSH connection check",
  hostPhase: {
    checking: "Checking…",
    reachable: "Check passed",
    offline: "Check failed",
    unknown: "Not checked",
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
  hostTabs: "Remote host tools",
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
} as const;
