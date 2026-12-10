export const terminalCopy = {
  terminal: {
    newTerminal: "New terminal",
    shell: "Shell",
    customCommand: "Custom command…",
    close: "Close terminal",
    closeFailed: "Could not close the remote terminal",
    exited: (code: number | null) =>
      code === null ? "exited" : `exited ${code}`,
    createFailed: "Could not start the terminal",
    sleep: "Sleep terminal",
    sleeping: "sleeping",
    sleepFailed: "Could not put the terminal to sleep",
    stopped: "stopped",
    restore: {
      notice: "This terminal was open when the app closed.",
      hint: "Restoring starts it again in its worktree. An agent picks up its conversation.",
      button: "Restore",
      failed: "Could not restore the terminal",
    },
    reconnect: {
      notice: "The connection to this SSH terminal was lost.",
      hint: "Reconnect to the same terminal on the host without restarting what was running.",
      button: "Reconnect",
    },
    closeDialog: {
      title: "Close this terminal?",
      body: "Whatever is running in it will be stopped.",
      keep: "Keep it open",
      confirm: "Close terminal",
    },
  },

  customCommand: {
    title: "Run a command",
    description: "It is typed into a new shell in this worktree.",
    label: "Command",
    placeholder: "claude --resume",
    run: "Run",
    cancel: "Cancel",
  },
} as const;
