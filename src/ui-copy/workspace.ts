export const workspaceCopy = {
  workspaces: {
    title: "Workspaces",
    unassigned: "No workspace",
    ungrouped: "Ungrouped",
    switch: (name: string) => `Switch workspace: ${name}`,
    add: "Add to workspace",
    addToGroup: "Add project to group…",
    attention: "An agent needs your attention",
    awayAttention: "An agent needs your attention in another workspace",
    create: "New workspace…",
    createTitle: "New workspace",
    createConfirm: "Create workspace",
    rename: "Rename workspace…",
    actions: (name: string) => `Actions for workspace ${name}`,
    renameTitle: "Rename workspace",
    delete: "Delete workspace…",
    deleteConfirm: "Delete workspace",
    deleteBody:
      "Direct projects go to No workspace. Existing groups become separate workspaces. Nothing is removed from disk.",
    deleteLinkedBody:
      "This stops following the linked directory. Direct projects go to No workspace and its groups become separate workspaces. Nothing is removed from disk.",
    formDescription: "A workspace contains projects and one level of groups.",
    destination: "Workspace",
    group: "Group",
    addLocation: (name: string) => `Adding to ${name}`,
  },
  summary: {
    projects: (n: number) => (n === 1 ? "1 project" : `${n} projects`),
    worktrees: (n: number) => (n === 1 ? "1 worktree" : `${n} worktrees`),
    running: (n: number) =>
      n === 1 ? "1 agent running" : `${n} agents running`,
    needsYou: (n: number) =>
      n === 1 ? "1 agent needs you" : `${n} agents need you`,
    empty: "Nothing inside",
  },

  folders: {
    newFolder: "New group…",
    rename: "Rename…",
    moveTo: "Move group…",
    delete: "Delete group…",
    actions: (name: string) => `Actions for group ${name}`,
    collapse: (name: string) => `Collapse ${name}`,
    expand: (name: string) => `Expand ${name}`,
    empty: "Empty group",
    createTitle: "New group",
    renameTitle: "Rename group",
    formDescription:
      "Groups contain projects, not other groups. Nothing on disk moves.",
    nameLabel: "Name",
    namePlaceholder: "Work",
    create: "Create group",
    save: "Save",
    cancel: "Cancel",
    deleteTitle: (name: string) => `Delete ${name}?`,
    deleteBody:
      "Its folders and projects move up one level. Nothing is removed from disk.",
    deleteConfirm: "Delete group",
    failed: "Could not save the folder",
    deleteLinkedBody:
      "The folder stops following its directory on disk. Its folders and projects move up one level. Nothing is removed from disk.",
    linkLabel: "Link to a folder on disk",
    linkHint:
      "Git repositories are discovered from this directory. The sidebar still shows only one level of groups.",
    linkChoose: "Choose folder…",
    linkChange: "Change folder…",
    linkClear: "Don't link",
    linkNone: "Not linked",
    linkChecking: "Looking at the folder…",
    linkPreview: (projects: number, folders: number, truncated: boolean) =>
      `${projects === 1 ? "1 project" : `${projects} projects`} in ${folders === 1 ? "1 folder" : `${folders} folders`}${truncated ? " or more" : ""}`,
    linkNothingYet: "No projects there yet. New ones appear on their own.",
    linkedTo: (path: string) => `Linked to ${path}`,
    notFound: "Not found",
    notFoundHint: (path: string) => `${path} was not found on disk`,
    rescan: "Rescan folder",
    rescanNamed: (name: string) => `Rescan ${name}`,
    unlinkNamed: (name: string) => `Unlink ${name} from disk…`,
    rescanned: "Folder is up to date",
    rescanFound: "Found changes on disk",
    unlink: "Unlink from disk…",
    unlinkTitle: (name: string) => `Unlink ${name}?`,
    unlinkBody:
      "It stops following its directory. The folders and projects it made stay here as ordinary ones. Nothing is removed from disk.",
    unlinkConfirm: "Unlink",
    unlinkFailed: "Could not unlink the folder",
    syncFailed: "Could not read the linked folders",
    createLinked: "Create and link",
  },

  move: {
    title: (name: string) => `Move ${name}`,
    description:
      "Choose its destination in the sidebar. Files, worktrees, and running terminals stay where they are.",
    topLevel: "Top level",
    current: "current",
    cannotMoveInside: "inside itself",
    confirm: "Move here",
    failed: "Could not move it",
  },

  sidebar: {
    title: "Projects",
    addProject: "Add project",
    toggle: "Toggle sidebar",
    emptyTitle: "No projects yet",
    emptyBody: "Add a project to see its worktrees.",
    loadError: "Could not load your repositories",
    activeOnly: "Active projects only",
    activeEmpty: "No project has a running terminal.",
    search: "Search projects and branches",
    searchPlaceholder: "Search",
    noMatches: "No project or branch matches.",
  },

  addProject: {
    title: "Add project",
    machine: "Machine",
    open: "Open folder",
    openDescription: "An existing git repository.",
    clone: "Clone repository",
    cloneDescription: "From a Git URL.",
    create: "New project",
    createDescription: "An empty git repository.",
    nameLabel: "Project name",
    namePlaceholder: "my-project",
    urlLabel: "Git URL",
    urlPlaceholder: "https://github.com/example/project.git",
    locationLabel: "Location",
    noLocation: "No folder chosen",
    chooseLocation: "Choose folder…",
    managedClone: "Lynx keeps the clone in its own folder on that machine.",
    back: "Back",
    submitOpen: "Add project",
    submitClone: "Clone",
    cloning: "Cloning…",
    submitCreate: "Create project",
  },

  repo: {
    moveToFolder: "Move project…",
    newWorktree: "New worktree",
    refresh: "Refresh worktrees",
    removeFromList: "Remove from list",
    actions: (name: string) => `Actions for ${name}`,
    collapse: (name: string) => `Collapse ${name}`,
    expand: (name: string) => `Expand ${name}`,
    missing: "Not found",
    missingHint: (path: string) => `${path} was not found on disk`,
  },

  agent: {
    status: {
      working: "working",
      needsYou: "needs you",
      done: "done",
      idle: "idle",
      unknown: "status unknown",
    },
    group: (count: number, running: number) => {
      const agents = count === 1 ? "1 agent" : `${count} agents`;
      return running > 0 ? `${agents}, ${running} running` : agents;
    },
    exited: (code: number | null) =>
      code === null ? "exited" : `exited with code ${code}`,
  },

  worktree: {
    primary: "primary",
    detached: "detached",
    creating: (name: string) => `Creating ${name}…`,
    missingDirectory: "Folder is missing",
    locked: "Locked",
    actions: (name: string) => `Actions for ${name}`,
    remove: "Remove worktree…",
    runningTerminals: (count: number) =>
      count === 1 ? "1 running terminal" : `${count} running terminals`,
    noTerminals: "No running terminals",
  },

  newWorktree: {
    title: "New worktree",
    description: "Creates a branch and a folder next to the repository.",
    nameLabel: "Name",
    nameHint: "Used for the branch and the folder.",
    namePlaceholder: "feature/login",
    baseLabel: "Start from",
    loadingRefs: "Loading branches…",
    searchBranches: "Search branches…",
    noBranches: "No branches match.",
    moreBranches: (shown: number, total: number) =>
      `Showing ${shown} of ${total}. Type to narrow the list.`,
    create: "Create worktree",
    cancel: "Cancel",
  },

  cleanUp: {
    merged: "This pull request is merged.",
    button: "Clean up worktree",
    title: (name: string) => `Clean up ${name}?`,
    body: (branch: string) =>
      `The pull request is merged, so this removes the worktree folder and its branch ${branch}, and closes its terminals. It stops if there are uncommitted changes.`,
    confirm: "Remove worktree and branch",
    cancel: "Cancel",
    cleaned: (name: string) => `${name} was cleaned up.`,
    branchKept: (branch: string, reason: string) =>
      `Branch ${branch} was kept: ${reason}.`,
    hasChanges:
      "This worktree has uncommitted changes, so it was not removed. Commit or discard them, or remove it from the sidebar.",
    failed: "Could not clean up the worktree",
  },

  removeWorktree: {
    title: (name: string) => `Remove ${name}?`,
    body: "This deletes the worktree folder and closes its terminals. The branch is deleted only when all of its commits are merged.",
    confirm: "Remove",
    changesTitle: "This worktree has uncommitted changes",
    changesBody: "Removing it now will discard them. This cannot be undone.",
    confirmForce: "Discard changes and remove",
    cancel: "Cancel",
    branchKept: (branch: string, reason: string) =>
      `Branch ${branch} was kept: ${reason}.`,
    failed: "Could not remove the worktree",
  },

  removeRepo: {
    title: (name: string) => `Remove ${name} from the list?`,
    body: "Nothing is deleted from disk. Its worktrees stay where they are.",
    linkedBody:
      "Nothing is deleted from disk. It was found by a linked folder, so it stays out of the list until you unlink that folder.",
    confirm: "Remove from list",
    cancel: "Cancel",
  },

  emptyWorktree: {
    title: (name: string) => `Nothing is running in ${name}`,
    body: "Start an agent or open a shell.",
  },

  welcome: {
    title: "Add a project to get started",
    body: "Each task gets its own git worktree, with its agents and terminals next to it.",
  },
} as const;
