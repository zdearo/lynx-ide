export const botExecutionCopy = {
  title: "Execution access",
  hint: "Control where this bot can run commands and launch Team workers.",
  load: "Loading execution access…",
  retry: "Try again",
  legacy: "Existing permissions",
  legacyHint:
    "Commands use your existing rules. Delegated workers still use Lynx’s existing agent launch behavior and are not isolated to a worktree.",
  worktree: "Worktree only",
  worktreeHint:
    "Run local, offline task commands inside their exact worktree. Isolated commands do not inherit your home, credentials or network.",
  isolationReady: "Local Linux command isolation is available.",
  isolationHelp: "This is not a sandbox for the full interactive agent.",
  unsupported:
    "Interactive agents and SSH commands do not run in this sandbox. Interactive workers require a host exception; Lynx never switches automatically.",
  refresh: "Check again",
  exceptions: "Host access exceptions",
  exceptionsHint:
    "A Team worker can read and change anything its operating-system account can access. Lynx does not grant administrator privileges.",
  host: "Host",
  local: "This computer",
  always: "Allow on this host…",
  once: "Allow for this task…",
  revoke: "Revoke",
  noGrants: "No host access exceptions.",
  tasks: "Pending direct-chat tasks",
  noTasks:
    "Task-specific access appears after this bot creates a pending task.",
  allowedOnce: "Revoke one-task access",
  confirmation: "Confirm execution access",
  compatibilityConfirm:
    "Existing permissions can launch agents outside a worktree sandbox. Returning to this mode clears host exceptions.",
  hostConfirm:
    "On this host the selected worker can use the files and credentials available to its operating-system account. Grant access only to a host you trust.",
  oneTaskConfirm:
    "This applies to the pending task and its exact worktree. You must select that worktree when launching the worker.",
  revokeHint:
    "Revoking blocks new launches and assignments. Stop a running terminal separately if needed. A one-task terminal cannot be restored after restart.",
  cancel: "Cancel",
  confirm: "Confirm",
};
