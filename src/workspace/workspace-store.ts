import { create } from "zustand";

import { isMirrored } from "@/workspace/projects/linked-folders";

import {
  commands,
  type Folder,
  type RemoveWorktreeResult,
  type Repo,
  type WorktreeInfo,
} from "@/bindings";
import { IpcRequestError, unwrap } from "@/lib/ipc-result";
import { forgetSidebarIcon } from "@/sidebar-icons/sidebar-icon-store";
import { forEachBounded } from "@/workspace/projects/bounded-concurrency";
import {
  projectScopes,
  scopeOwningPath,
  type ScopeId,
} from "@/workspace/projects/project-scopes";
import { visibleFirst } from "@/workspace/projects/repo-load-order";
import {
  MAIN_WINDOW_LABEL,
  windowLabelFromEnvironment,
} from "@/windows/window-identity";
import {
  filterIsUnrestricted,
  filterScopeForWindow,
  ownerOfWorktree,
  windowContentFilter,
} from "@/windows/window-ownership";
import { useWindowStore } from "@/windows/window-store";

const WORKSPACE_VIEW_KEY = "lynx-ide.workspaceView";
const SELECTED_WORKTREE_KEY = "lynx-ide.selectedWorktree";
const scopeKey = (id: ScopeId) => id ?? "";

function storageKey(base: string, label: string): string {
  return label === MAIN_WINDOW_LABEL ? base : `${base}:${label}`;
}

/** Worktree lists read at the same time; each one is a `git` process. */
const WORKTREE_LOAD_LIMIT = 6;
/** Repos read before the sidebar is drawn again: one redraw per repo would redraw every repo each time. */
const WORKTREE_BATCH = 8;

let nextPendingId = 0;

export interface PendingWorktree {
  id: string;
  repoId: string;
  name: string;
}

/** The "New worktree" dialog is open exactly when a draft exists. */
export interface WorktreeDraft {
  repoId: string;
  name: string;
  baseRef: string | null;
  error: string | null;
}

interface WorkspaceState {
  loaded: boolean;
  repos: Repo[];
  folders: Folder[];
  worktrees: Record<string, WorktreeInfo[]>;
  collapsedRepoIds: Record<string, boolean>;
  selectedWorktreePath: string | null;
  activeWorkspaceId: ScopeId;
  workspaceSelections: Record<string, string>;
  switchWorkspace: (id: ScopeId) => void;
  pending: PendingWorktree[];
  draft: WorktreeDraft | null;

  load: () => Promise<void>;
  /** Reloads repos and folders together, since a move changes both. */
  refreshStructure: () => Promise<void>;
  refreshAll: () => Promise<void>;
  /** With `sourcePath` the folder mirrors that directory on disk. */
  createFolder: (
    name: string,
    parentId: string | null,
    sourcePath?: string | null,
  ) => Promise<Folder>;
  renameFolder: (folderId: string, name: string) => Promise<Folder>;
  moveFolder: (folderId: string, parentId: string | null) => Promise<void>;
  deleteFolder: (folderId: string) => Promise<void>;
  /** The folder and what it made stay, as ordinary folders and projects. */
  unlinkFolder: (folderId: string) => Promise<void>;
  /** Reads a linked folder's directory again, past the short cache. True when the sidebar changed. */
  rescanLinkedFolder: (folderId: string) => Promise<boolean>;
  setFolderCollapsed: (folderId: string, collapsed: boolean) => Promise<void>;
  moveRepo: (repoId: string, folderId: string | null) => Promise<void>;
  refreshWorktrees: (repoId: string) => Promise<void>;
  addRepo: (path: string, destination?: ScopeId) => Promise<Repo>;
  createProject: (
    parentPath: string,
    name: string,
    destination?: ScopeId,
  ) => Promise<Repo>;
  cloneProject: (
    parentPath: string,
    url: string,
    destination?: ScopeId,
  ) => Promise<Repo>;
  removeRepo: (repoId: string) => Promise<void>;
  selectWorktree: (path: string) => void;
  /** Reconciles the selection after another window claimed or returned content. */
  syncWindowScope: () => void;
  toggleRepo: (repoId: string) => void;
  openNewWorktree: (repoId: string) => void;
  closeNewWorktree: () => void;
  createWorktree: (draft: WorktreeDraft) => Promise<void>;
  removeWorktree: (
    repoId: string,
    path: string,
    force: boolean,
  ) => Promise<RemoveWorktreeResult>;
  /** Removes the worktree and branch of a merged pull request; the backend checks GitHub itself. */
  cleanUpMergedWorktree: (
    repoId: string,
    path: string,
  ) => Promise<RemoveWorktreeResult>;
}

export const useWorkspaceStore = create<WorkspaceState>((set, get) => {
  const initialLabel =
    useWindowStore.getState().label || windowLabelFromEnvironment();
  const saved = readWorkspaceView(initialLabel);
  const index = () => projectScopes(get().folders, get().repos);
  const ownershipContext = () => ({
    repos: get().repos,
    folders: get().folders,
    worktrees: get().worktrees,
  });
  const labelNow = () => useWindowStore.getState().label || initialLabel;
  const ownsPath = (
    path: string,
    label: string,
    windows: ReturnType<typeof useWindowStore.getState>["windows"],
  ) => ownerOfWorktree(windows, ownershipContext(), path) === label;

  const commitSelection = (id: ScopeId, path: string | null) => {
    const state = get();
    let workspaceSelections = state.workspaceSelections;
    if (path && workspaceSelections[scopeKey(id)] !== path) {
      workspaceSelections = { ...workspaceSelections, [scopeKey(id)]: path };
    }
    if (
      state.activeWorkspaceId !== id ||
      state.selectedWorktreePath !== path ||
      state.workspaceSelections !== workspaceSelections
    ) {
      set({
        activeWorkspaceId: id,
        selectedWorktreePath: path,
        workspaceSelections,
      });
    }
    const label = labelNow();
    rememberSelection(path, label);
    rememberWorkspaceView(id, workspaceSelections, label);
  };

  const select = (path: string) => {
    const window = useWindowStore.getState();
    if (!ownsPath(path, window.label, window.windows)) return;
    const id = scopeOwningPath(index(), get().worktrees, path);
    commitSelection(id === undefined ? get().activeWorkspaceId : id, path);
  };

  const firstOwnedWorktree = (
    scope: ReturnType<typeof index>["scopes"][number],
    worktrees: Record<string, WorktreeInfo[]>,
    label: string,
    windows: ReturnType<typeof useWindowStore.getState>["windows"],
    preferred?: string,
  ): string | null => {
    const available: string[] = [];
    for (const repo of scope.repos) {
      if (repo.missing) continue;
      for (const worktree of worktrees[repo.id] ?? []) {
        if (!worktree.prunable && ownsPath(worktree.path, label, windows))
          available.push(worktree.path);
      }
    }
    if (preferred && available.includes(preferred)) return preferred;
    return available[0] ?? null;
  };

  /** The worktrees of a repo, or null when its folder is gone: the sidebar then keeps what it had. */
  const readWorktrees = async (repoId: string) => {
    try {
      return await unwrap(commands.listWorktrees(repoId));
    } catch (error) {
      if (!(error instanceof IpcRequestError)) throw error;
      return null;
    }
  };

  /** Keeps the selection pointing at a worktree this window still owns. */
  const reconcileSelection = (firstLoad = false) => {
    const {
      worktrees,
      activeWorkspaceId,
      selectedWorktreePath,
      workspaceSelections,
      loaded,
    } = get();
    const scopes = index();
    const window = useWindowStore.getState();
    const label = window.label;
    const filter = windowContentFilter(window.windows, label);
    const unrestricted = filterIsUnrestricted(filter);
    const allowedScopes = unrestricted
      ? scopes.scopes
      : scopes.scopes.filter(
          (scope) => filterScopeForWindow(scope, worktrees, filter) !== null,
        );
    const scopesHaveAvailable = (scope: (typeof scopes.scopes)[number]) =>
      firstOwnedWorktree(scope, worktrees, label, window.windows) !== null;

    const selectedOwner =
      selectedWorktreePath !== null
        ? scopeOwningPath(scopes, worktrees, selectedWorktreePath)
        : undefined;
    const selectedAvailable = Boolean(
      selectedWorktreePath &&
      selectedOwner !== undefined &&
      ownsPath(selectedWorktreePath, label, window.windows),
    );

    let id: ScopeId;
    let path: string | null;
    if (selectedAvailable && selectedWorktreePath) {
      // A null scope is No workspace, a real destination: only an undefined owner falls back.
      id = selectedOwner === undefined ? activeWorkspaceId : selectedOwner;
      path = selectedWorktreePath;
    } else {
      const activeScope = scopes.byId.get(activeWorkspaceId);
      const activeAllowed = Boolean(
        activeScope &&
        allowedScopes.some(
          (scope) =>
            (scope.workspace?.id ?? null) ===
            (activeScope.workspace?.id ?? null),
        ),
      );
      const firstWithWorktree =
        firstLoad && saved === null && !selectedWorktreePath && unrestricted
          ? get().repos.find(
              (repo) =>
                !repo.missing &&
                worktrees[repo.id]?.some(
                  (entry) =>
                    !entry.prunable &&
                    ownsPath(entry.path, label, window.windows),
                ),
            )
          : undefined;
      let chosen: (typeof scopes.scopes)[number] | undefined;
      if (firstWithWorktree) {
        const scopeId = scopes.byRepo.get(firstWithWorktree.id);
        chosen = scopeId !== undefined ? scopes.byId.get(scopeId) : undefined;
      } else if (activeAllowed) {
        chosen = activeScope;
      } else {
        chosen = allowedScopes.find(scopesHaveAvailable) ?? allowedScopes[0];
      }
      if (!chosen) {
        if (loaded || selectedWorktreePath !== null) {
          commitSelection(activeWorkspaceId, null);
        } else {
          commitSelection(null, null);
        }
        return;
      }
      id = chosen.workspace?.id ?? null;
      const preferred =
        (!selectedAvailable && selectedWorktreePath !== null
          ? undefined
          : selectedWorktreePath) ?? workspaceSelections[scopeKey(id)];
      path = firstOwnedWorktree(
        chosen,
        worktrees,
        label,
        window.windows,
        preferred,
      );
      if (path === null && (!firstLoad || !unrestricted)) {
        const withContent = allowedScopes.find(scopesHaveAvailable);
        if (withContent && (withContent.workspace?.id ?? null) !== id) {
          id = withContent.workspace?.id ?? null;
          path = firstOwnedWorktree(
            withContent,
            worktrees,
            label,
            window.windows,
            workspaceSelections[scopeKey(id)],
          );
        }
      }
    }
    commitSelection(id, path);
  };

  const loadUnseenWorktrees = async () => {
    const unread = get().repos.filter((repo) => !(repo.id in get().worktrees));
    await forEachBounded(unread, WORKTREE_LOAD_LIMIT, (repo) =>
      get().refreshWorktrees(repo.id),
    );
  };

  /** Shows a repo the backend just registered, and selects its main worktree. */
  const registerRepo = async (repo: Repo) => {
    set((state) => ({
      repos: state.repos.some((r) => r.id === repo.id)
        ? state.repos
        : [...state.repos, repo],
      collapsedRepoIds: { ...state.collapsedRepoIds, [repo.id]: false },
    }));
    await get().refreshWorktrees(repo.id);
    const main = get().worktrees[repo.id]?.[0];
    if (main) {
      select(main.path);
      const scope = index().byId.get(get().activeWorkspaceId);
      const group = scope?.nodes.find(
        (node) =>
          node.kind === "folder" &&
          node.children.some(
            (child) => child.kind === "repo" && child.repo.id === repo.id,
          ),
      );
      if (group?.kind === "folder" && group.folder.collapsed) {
        await get()
          .setFolderCollapsed(group.folder.id, false)
          .catch(() => undefined);
      }
    }
    return repo;
  };

  return {
    loaded: false,
    repos: [],
    folders: [],
    worktrees: {},
    collapsedRepoIds: {},
    selectedWorktreePath: readRememberedSelection(initialLabel),
    activeWorkspaceId: saved?.id ?? null,
    workspaceSelections: saved?.paths ?? {},
    switchWorkspace(id) {
      const workspace = index().byId.get(id);
      if (!workspace || id === get().activeWorkspaceId) return;
      const window = useWindowStore.getState();
      commitSelection(
        id,
        firstOwnedWorktree(
          workspace,
          get().worktrees,
          window.label,
          window.windows,
          get().workspaceSelections[scopeKey(id)],
        ),
      );
    },
    pending: [],
    draft: null,

    async load() {
      await get().refreshStructure();
      await get().refreshAll();
      set({ loaded: true });
    },

    async refreshStructure() {
      const [repos, folders] = await Promise.all([
        unwrap(commands.listRepos()),
        unwrap(commands.listFolders()),
      ]);
      const ids = new Set(repos.map((repo) => repo.id));
      const removed = Object.keys(get().worktrees).filter((id) => !ids.has(id));
      const selected = get().selectedWorktreePath;
      const selectedWasRemoved = removed.some((id) =>
        get().worktrees[id].some((worktree) => worktree.path === selected),
      );
      set((state) => {
        const collapsed = new Map(
          state.folders
            .filter(isMirrored)
            .map((folder) => [folder.id, folder.collapsed]),
        );
        return {
          repos,
          // A projected folder has no row in SQLite, but the sidebar still remembers its fold until the app closes.
          folders: folders.map((folder) => {
            const local = isMirrored(folder)
              ? collapsed.get(folder.id)
              : undefined;
            return local === undefined || local === folder.collapsed
              ? folder
              : { ...folder, collapsed: local };
          }),
          worktrees: removed.length
            ? Object.fromEntries(
                Object.entries(state.worktrees).filter(([id]) => ids.has(id)),
              )
            : state.worktrees,
        };
      });
      // An already-visible repo may stop appearing in a linked folder while this app is open.
      if (selectedWasRemoved || get().loaded) reconcileSelection();
    },

    async createFolder(name, parentId, sourcePath = null) {
      const folder = await unwrap(
        commands.createFolder(name, parentId, sourcePath),
      );
      await get().refreshStructure();
      if (sourcePath) await loadUnseenWorktrees();
      if (parentId === null) get().switchWorkspace(folder.id);
      else reconcileSelection();
      return folder;
    },

    async renameFolder(folderId, name) {
      const folder = await unwrap(commands.renameFolder(folderId, name));
      await get().refreshStructure();
      return folder;
    },

    async moveFolder(folderId, parentId) {
      await unwrap(commands.moveFolder(folderId, parentId));
      await get().refreshStructure();
    },

    async deleteFolder(folderId) {
      await unwrap(commands.deleteFolder(folderId));
      forgetSidebarIcon("workspace", folderId);
      await get().refreshStructure();
    },

    async unlinkFolder(folderId) {
      await unwrap(commands.unlinkFolder(folderId));
      await get().refreshStructure();
    },

    async rescanLinkedFolder(folderId) {
      const changed = await unwrap(commands.rescanLinkedFolder(folderId));
      // Other backend operations can refresh the disk cache without updating the sidebar.
      await get().refreshStructure();
      // Only repos the sidebar has not read yet; the rest are already known.
      await loadUnseenWorktrees();
      reconcileSelection();
      return changed;
    },

    /** Optimistic: the sidebar toggles at once and is re-read if the backend refuses. */
    async setFolderCollapsed(folderId, collapsed) {
      const folder = get().folders.find(({ id }) => id === folderId);
      set((state) => ({
        folders: state.folders.map((f) =>
          f.id === folderId ? { ...f, collapsed } : f,
        ),
      }));
      if (folder && isMirrored(folder)) return;
      try {
        await unwrap(commands.setFolderCollapsed(folderId, collapsed));
      } catch (error) {
        await get().refreshStructure();
        throw error;
      }
    },

    async moveRepo(repoId, folderId) {
      await unwrap(commands.moveRepo(repoId, folderId));
      await get().refreshStructure();
    },

    async refreshAll() {
      // One `git worktree list` per repo: with many linked projects they must not all start at once.
      const { repos, folders } = get();
      let batch: Record<string, WorktreeInfo[]> = {};
      let count = 0;
      const flush = () => {
        if (count === 0) return;
        const lists = batch;
        batch = {};
        count = 0;
        set((state) => ({
          worktrees: {
            ...state.worktrees,
            ...Object.fromEntries(
              state.repos
                .filter((repo) => repo.id in lists)
                .map((repo) => [repo.id, lists[repo.id]]),
            ),
          },
        }));
      };
      await forEachBounded(
        visibleFirst(repos, folders),
        WORKTREE_LOAD_LIMIT,
        async (repo) => {
          const list = await readWorktrees(repo.id);
          if (!list) return;
          batch[repo.id] = list;
          if (++count >= WORKTREE_BATCH) flush();
        },
      );
      flush();
      reconcileSelection(!get().loaded);
    },

    async refreshWorktrees(repoId) {
      const list = await readWorktrees(repoId);
      if (list && get().repos.some((repo) => repo.id === repoId)) {
        set((state) => ({ worktrees: { ...state.worktrees, [repoId]: list } }));
      }
    },

    async addRepo(path, destination = get().activeWorkspaceId) {
      return registerRepo(await unwrap(commands.addRepo(path, destination)));
    },

    async createProject(
      parentPath,
      name,
      destination = get().activeWorkspaceId,
    ) {
      return registerRepo(
        await unwrap(commands.createProject(parentPath, name, destination)),
      );
    },

    async cloneProject(parentPath, url, destination = get().activeWorkspaceId) {
      return registerRepo(
        await unwrap(commands.cloneProject(parentPath, url, destination)),
      );
    },

    async removeRepo(repoId) {
      await unwrap(commands.removeRepo(repoId));
      forgetSidebarIcon("project", repoId);
      set((state) => {
        const worktrees = { ...state.worktrees };
        delete worktrees[repoId];
        return {
          repos: state.repos.filter((repo) => repo.id !== repoId),
          worktrees,
        };
      });
      reconcileSelection();
    },

    selectWorktree: select,

    syncWindowScope() {
      if (!get().loaded) return;
      reconcileSelection();
    },

    toggleRepo(repoId) {
      set((state) => ({
        collapsedRepoIds: {
          ...state.collapsedRepoIds,
          [repoId]: !state.collapsedRepoIds[repoId],
        },
      }));
    },

    openNewWorktree(repoId) {
      set({ draft: { repoId, name: "", baseRef: null, error: null } });
    },

    closeNewWorktree() {
      set({ draft: null });
    },

    /**
     * Closes the dialog at once and shows a progress row. If Git refuses, the
     * dialog reopens with what was typed and the reason, so nothing is lost.
     */
    async createWorktree(draft) {
      const pending: PendingWorktree = {
        id: `pending-${++nextPendingId}`,
        repoId: draft.repoId,
        name: draft.name.trim(),
      };
      set((state) => ({
        draft: null,
        pending: [...state.pending, pending],
        collapsedRepoIds: { ...state.collapsedRepoIds, [draft.repoId]: false },
      }));

      try {
        const created = await unwrap(
          commands.createWorktree(draft.repoId, draft.name, draft.baseRef),
        );
        await get().refreshWorktrees(draft.repoId);
        select(created.path);
      } catch (error) {
        const message = error instanceof Error ? error.message : String(error);
        set({ draft: { ...draft, error: message } });
      } finally {
        set((state) => ({
          pending: state.pending.filter((item) => item.id !== pending.id),
        }));
      }
    },

    async removeWorktree(repoId, path, force) {
      const result = await unwrap(commands.removeWorktree(repoId, path, force));
      await get().refreshWorktrees(repoId);
      reconcileSelection();
      return result;
    },

    async cleanUpMergedWorktree(repoId, path) {
      const result = await unwrap(commands.cleanUpMergedWorktree(repoId, path));
      await get().refreshWorktrees(repoId);
      reconcileSelection();
      return result;
    },
  };
});

// localStorage can be blocked or empty; the remembered selection is only a convenience.
function readRememberedSelection(label: string): string | null {
  try {
    return localStorage.getItem(storageKey(SELECTED_WORKTREE_KEY, label));
  } catch {
    return null;
  }
}

function rememberSelection(path: string | null, label: string) {
  try {
    const key = storageKey(SELECTED_WORKTREE_KEY, label);
    if (path === null) localStorage.removeItem(key);
    else localStorage.setItem(key, path);
  } catch {
    // Not remembering is fine.
  }
}

function readWorkspaceView(label: string): {
  id: ScopeId;
  paths: Record<string, string>;
} | null {
  try {
    const raw = localStorage.getItem(storageKey(WORKSPACE_VIEW_KEY, label));
    if (!raw) return null;
    const saved: unknown = JSON.parse(raw);
    if (
      !saved ||
      typeof saved !== "object" ||
      !("id" in saved) ||
      !(saved.id === null || typeof saved.id === "string") ||
      !("paths" in saved) ||
      !saved.paths ||
      typeof saved.paths !== "object"
    )
      return null;
    const paths = Object.fromEntries(
      Object.entries(saved.paths).filter(
        (entry): entry is [string, string] => typeof entry[1] === "string",
      ),
    );
    return { id: saved.id, paths };
  } catch {
    return null;
  }
}

function rememberWorkspaceView(
  id: ScopeId,
  paths: Record<string, string>,
  label: string,
) {
  try {
    localStorage.setItem(
      storageKey(WORKSPACE_VIEW_KEY, label),
      JSON.stringify({ id, paths }),
    );
  } catch {
    // Optional local convenience.
  }
}

useWindowStore.subscribe((state, previous) => {
  if (state.windows !== previous.windows || state.label !== previous.label) {
    useWorkspaceStore.getState().syncWindowScope();
  }
});
