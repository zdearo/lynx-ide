import { beforeEach, describe, expect, it, vi } from "vitest";

import { commands } from "@/bindings";
import { failure, ok, worktree } from "@/test-support";
import { useWorkspaceStore } from "@/workspace/workspace-store";

vi.mock("@/bindings", () => ({
  commands: {
    listRepos: vi.fn(),
    listFolders: vi.fn(),
    createFolder: vi.fn(),
    renameFolder: vi.fn(),
    moveFolder: vi.fn(),
    deleteFolder: vi.fn(),
    unlinkFolder: vi.fn(),
    rescanLinkedFolder: vi.fn(),
    setFolderCollapsed: vi.fn(),
    moveRepo: vi.fn(),
    addRepo: vi.fn(),
    createProject: vi.fn(),
    removeRepo: vi.fn(),
    listWorktrees: vi.fn(),
    createWorktree: vi.fn(),
    removeWorktree: vi.fn(),
  },
}));

const api = vi.mocked(commands);
const initialState = useWorkspaceStore.getState();

const repoA = {
  id: "a",
  name: "api",
  path: "/work/api",
  folderId: null,
  linkedRootId: null,
  missing: false,
};
const repoB = {
  id: "b",
  name: "web",
  path: "/work/web",
  folderId: null,
  linkedRootId: null,
  missing: false,
};
const mainA = worktree("/work/api", { isMain: true, branch: "main" });
const mainB = worktree("/work/web", { isMain: true, branch: "main" });

beforeEach(() => {
  vi.resetAllMocks();
  api.listFolders.mockResolvedValue(ok([]));
  useWorkspaceStore.setState(initialState, true);
});

function listsByRepo(lists: Record<string, ReturnType<typeof worktree>[]>) {
  api.listWorktrees.mockImplementation(async (repoId: string) =>
    ok(lists[repoId] ?? []),
  );
}

describe("load", () => {
  it("loads repos and their worktrees, then selects the first main worktree", async () => {
    api.listRepos.mockResolvedValue(ok([repoA, repoB]));
    listsByRepo({ a: [mainA], b: [mainB] });

    await useWorkspaceStore.getState().load();

    const state = useWorkspaceStore.getState();
    expect(state.loaded).toBe(true);
    expect(state.repos).toEqual([repoA, repoB]);
    expect(state.worktrees.b).toEqual([mainB]);
    expect(state.selectedWorktreePath).toBe("/work/api");
  });

  it("keeps a selection that still exists", async () => {
    api.listRepos.mockResolvedValue(ok([repoA]));
    const feature = worktree("/work/api-worktrees/feature");
    listsByRepo({ a: [mainA, feature] });
    useWorkspaceStore.setState({ selectedWorktreePath: feature.path });

    await useWorkspaceStore.getState().load();

    expect(useWorkspaceStore.getState().selectedWorktreePath).toBe(
      feature.path,
    );
  });

  it("drops a remembered selection whose worktree is gone", async () => {
    api.listRepos.mockResolvedValue(ok([repoA]));
    listsByRepo({ a: [mainA] });
    useWorkspaceStore.setState({ selectedWorktreePath: "/gone" });

    await useWorkspaceStore.getState().load();

    expect(useWorkspaceStore.getState().selectedWorktreePath).toBe("/work/api");
  });

  it("selects nothing when there are no repos", async () => {
    api.listRepos.mockResolvedValue(ok([]));

    await useWorkspaceStore.getState().load();

    expect(useWorkspaceStore.getState().selectedWorktreePath).toBeNull();
  });
});

describe("refreshWorktrees", () => {
  it("keeps the last known list when the backend rejects the refresh", async () => {
    useWorkspaceStore.setState({ repos: [repoA], worktrees: { a: [mainA] } });
    api.listWorktrees.mockResolvedValue(failure("git", "folder vanished"));

    await useWorkspaceStore.getState().refreshWorktrees("a");

    expect(useWorkspaceStore.getState().worktrees.a).toEqual([mainA]);
  });
});

describe("createWorktree", () => {
  it("selects the new worktree of a project on a machine too", async () => {
    const id = "lynx-ssh-project:1";
    const made = worktree("lynx-ssh://2", { branch: "feat" });
    useWorkspaceStore.setState({
      repos: [{ ...repoA, id }],
      worktrees: { [id]: [] },
    });
    api.createWorktree.mockResolvedValue(ok(made));
    listsByRepo({ [id]: [made] });

    await useWorkspaceStore
      .getState()
      .createWorktree({ repoId: id, name: "feat", baseRef: null, error: null });

    expect(useWorkspaceStore.getState().selectedWorktreePath).toBe(made.path);
  });
});

describe("createProject", () => {
  it("registers the new repo like an opened one and selects its main worktree", async () => {
    const created = {
      id: "c",
      name: "notes",
      path: "/work/notes",
      folderId: null,
      linkedRootId: null,
      missing: false,
    };
    api.createProject.mockResolvedValue(ok(created));
    listsByRepo({
      c: [worktree("/work/notes", { isMain: true, branch: "main" })],
    });

    await useWorkspaceStore.getState().createProject("/work", "notes");

    expect(api.createProject).toHaveBeenCalledWith("/work", "notes", null);
    const state = useWorkspaceStore.getState();
    expect(state.repos).toEqual([created]);
    expect(state.selectedWorktreePath).toBe("/work/notes");
  });

  it("rejects with the backend's error and adds nothing", async () => {
    api.createProject.mockResolvedValue(
      failure("alreadyExists", "/work/notes already exists"),
    );

    await expect(
      useWorkspaceStore.getState().createProject("/work", "notes"),
    ).rejects.toMatchObject({ kind: "alreadyExists" });
    expect(useWorkspaceStore.getState().repos).toEqual([]);
  });
});

describe("addRepo", () => {
  it("adds the repo once and selects its main worktree", async () => {
    api.addRepo.mockResolvedValue(ok(repoA));
    listsByRepo({ a: [mainA] });

    await useWorkspaceStore.getState().addRepo("/work/api");
    await useWorkspaceStore.getState().addRepo("/work/api/src");

    const state = useWorkspaceStore.getState();
    expect(state.repos).toEqual([repoA]);
    expect(state.selectedWorktreePath).toBe("/work/api");
  });

  it("rejects with the backend's error and changes nothing", async () => {
    api.addRepo.mockResolvedValue(
      failure("notAGitRepo", "/tmp is not a git repository"),
    );

    await expect(
      useWorkspaceStore.getState().addRepo("/tmp"),
    ).rejects.toMatchObject({
      kind: "notAGitRepo",
    });
    expect(useWorkspaceStore.getState().repos).toEqual([]);
  });
});

describe("removeRepo", () => {
  it("forgets the repo and moves the selection off its worktrees", async () => {
    useWorkspaceStore.setState({
      repos: [repoA, repoB],
      worktrees: { a: [mainA], b: [mainB] },
      selectedWorktreePath: "/work/api",
    });
    api.removeRepo.mockResolvedValue(ok(null));

    await useWorkspaceStore.getState().removeRepo("a");

    const state = useWorkspaceStore.getState();
    expect(state.repos).toEqual([repoB]);
    expect(state.worktrees.a).toBeUndefined();
    expect(state.selectedWorktreePath).toBe("/work/web");
  });
});

describe("createWorktree", () => {
  const draft = {
    repoId: "a",
    name: " feature/x ",
    baseRef: "main",
    error: null,
  };

  it("closes the dialog at once, shows a progress row, then selects the new worktree", async () => {
    useWorkspaceStore.setState({
      repos: [repoA],
      worktrees: { a: [mainA] },
      draft,
    });
    const created = worktree("/work/api-worktrees/feature-x", {
      branch: "feature/x",
    });
    let finish: (value: ReturnType<typeof ok>) => void = () => {};
    api.createWorktree.mockReturnValue(
      new Promise((resolve) => {
        finish = resolve as typeof finish;
      }),
    );
    listsByRepo({ a: [mainA, created] });

    const creating = useWorkspaceStore.getState().createWorktree(draft);

    let state = useWorkspaceStore.getState();
    expect(state.draft).toBeNull();
    expect(state.pending).toHaveLength(1);
    expect(state.pending[0]).toMatchObject({ repoId: "a", name: "feature/x" });

    finish(ok(created));
    await creating;

    state = useWorkspaceStore.getState();
    expect(state.pending).toEqual([]);
    expect(state.worktrees.a).toEqual([mainA, created]);
    expect(state.selectedWorktreePath).toBe(created.path);
    expect(api.createWorktree).toHaveBeenCalledWith("a", " feature/x ", "main");
  });

  it("reopens the dialog with what was typed and the reason when Git refuses", async () => {
    useWorkspaceStore.setState({ repos: [repoA], worktrees: { a: [mainA] } });
    api.createWorktree.mockResolvedValue(
      failure("alreadyExists", "branch feature/x already exists"),
    );

    await useWorkspaceStore.getState().createWorktree(draft);

    const state = useWorkspaceStore.getState();
    expect(state.pending).toEqual([]);
    expect(state.draft).toEqual({
      ...draft,
      error: "branch feature/x already exists",
    });
    expect(state.selectedWorktreePath).toBeNull();
  });

  it("expands a collapsed repo so the progress row is visible", async () => {
    useWorkspaceStore.setState({
      repos: [repoA],
      worktrees: { a: [mainA] },
      collapsedRepoIds: { a: true },
    });
    api.createWorktree.mockResolvedValue(failure("git", "boom"));

    await useWorkspaceStore.getState().createWorktree(draft);

    expect(useWorkspaceStore.getState().collapsedRepoIds.a).toBe(false);
  });
});

describe("removeWorktree", () => {
  const feature = worktree("/work/api-worktrees/feature");

  it("refreshes the list and falls back to main when the selected worktree vanished", async () => {
    useWorkspaceStore.setState({
      repos: [repoA],
      worktrees: { a: [mainA, feature] },
      selectedWorktreePath: feature.path,
    });
    const result = {
      branch: "feature",
      branchDeleted: true,
      branchKeptReason: null,
    };
    api.removeWorktree.mockResolvedValue(ok(result));
    listsByRepo({ a: [mainA] });

    await expect(
      useWorkspaceStore.getState().removeWorktree("a", feature.path, false),
    ).resolves.toEqual(result);

    const state = useWorkspaceStore.getState();
    expect(state.worktrees.a).toEqual([mainA]);
    expect(state.selectedWorktreePath).toBe("/work/api");
  });

  it("rejects with the kind so the UI can offer a forced removal", async () => {
    api.removeWorktree.mockResolvedValue(
      failure("worktreeHasChanges", "the worktree has uncommitted changes"),
    );

    await expect(
      useWorkspaceStore.getState().removeWorktree("a", feature.path, false),
    ).rejects.toMatchObject({ kind: "worktreeHasChanges" });
  });
});

describe("repo sections and the dialog", () => {
  it("toggles a repo section", () => {
    useWorkspaceStore.getState().toggleRepo("a");
    expect(useWorkspaceStore.getState().collapsedRepoIds.a).toBe(true);
    useWorkspaceStore.getState().toggleRepo("a");
    expect(useWorkspaceStore.getState().collapsedRepoIds.a).toBe(false);
  });

  it("opens an empty draft for a repo and closes it", () => {
    useWorkspaceStore.getState().openNewWorktree("a");
    expect(useWorkspaceStore.getState().draft).toEqual({
      repoId: "a",
      name: "",
      baseRef: null,
      error: null,
    });
    useWorkspaceStore.getState().closeNewWorktree();
    expect(useWorkspaceStore.getState().draft).toBeNull();
  });
});

describe("folders", () => {
  const ordinary = { sourcePath: null, linkedRootId: null, missing: false };
  const work = {
    id: "work",
    name: "Work",
    parentId: null,
    collapsed: false,
    ...ordinary,
  };
  const repoInWork = {
    id: "a",
    name: "api",
    path: "/work/api",
    folderId: "work",
    linkedRootId: null,
    missing: false,
  };

  it("loads folders together with repos", async () => {
    api.listRepos.mockResolvedValue(ok([repoA]));
    api.listFolders.mockResolvedValue(ok([work]));
    listsByRepo({ a: [mainA] });

    await useWorkspaceStore.getState().load();

    expect(useWorkspaceStore.getState().folders).toEqual([work]);
  });

  it("does not toggle the workspace as if it were a group when a folder is created inside a collapsed one", async () => {
    const collapsed = { ...work, collapsed: true };
    useWorkspaceStore.setState({ folders: [collapsed] });
    api.createFolder.mockResolvedValue(
      ok({
        id: "x",
        name: "X",
        parentId: "work",
        collapsed: false,
        ...ordinary,
      }),
    );
    api.setFolderCollapsed.mockResolvedValue(ok(null));
    api.listFolders.mockResolvedValue(ok([{ ...work, collapsed: false }]));
    api.listRepos.mockResolvedValue(ok([]));

    await useWorkspaceStore.getState().createFolder("X", "work");

    expect(api.setFolderCollapsed).not.toHaveBeenCalled();
  });

  it("collapses a folder at once and re-reads the truth when the backend refuses", async () => {
    useWorkspaceStore.setState({ folders: [work] });
    api.setFolderCollapsed.mockResolvedValue(
      failure("folderNotFound", "folder not found: work"),
    );
    api.listFolders.mockResolvedValue(ok([work]));
    api.listRepos.mockResolvedValue(ok([]));

    await expect(
      useWorkspaceStore.getState().setFolderCollapsed("work", true),
    ).rejects.toMatchObject({
      kind: "folderNotFound",
    });

    expect(useWorkspaceStore.getState().folders[0].collapsed).toBe(false);
  });

  it("moves a repo and reloads the structure so the tree reflects it", async () => {
    useWorkspaceStore.setState({ folders: [work], repos: [repoA] });
    api.moveRepo.mockResolvedValue(ok(null));
    api.listRepos.mockResolvedValue(ok([repoInWork]));
    api.listFolders.mockResolvedValue(ok([work]));

    await useWorkspaceStore.getState().moveRepo("a", "work");

    expect(api.moveRepo).toHaveBeenCalledWith("a", "work");
    expect(useWorkspaceStore.getState().repos[0].folderId).toBe("work");
  });

  it("deleting a folder reloads what moved up out of it", async () => {
    useWorkspaceStore.setState({ folders: [work], repos: [repoInWork] });
    api.deleteFolder.mockResolvedValue(ok(null));
    api.listFolders.mockResolvedValue(ok([]));
    api.listRepos.mockResolvedValue(ok([{ ...repoInWork, folderId: null }]));

    await useWorkspaceStore.getState().deleteFolder("work");

    expect(useWorkspaceStore.getState().folders).toEqual([]);
    expect(useWorkspaceStore.getState().repos[0].folderId).toBeNull();
  });
});

describe("linked folders", () => {
  const linkedRoot = {
    id: "code",
    name: "Code",
    parentId: null,
    collapsed: false,
    sourcePath: "/home/dev/code",
    linkedRootId: "code",
    missing: false,
  };
  const found = {
    id: "n",
    name: "new-repo",
    path: "/home/dev/code/new-repo",
    folderId: "code",
    linkedRootId: "code",
    missing: false,
  };

  it("creates a folder that follows a directory when given its path", async () => {
    api.createFolder.mockResolvedValue(ok(linkedRoot));
    api.listFolders.mockResolvedValue(ok([linkedRoot]));
    api.listRepos.mockResolvedValue(ok([]));

    await useWorkspaceStore
      .getState()
      .createFolder("Code", null, "/home/dev/code");

    expect(api.createFolder).toHaveBeenCalledWith(
      "Code",
      null,
      "/home/dev/code",
    );
  });

  it("creates an ordinary folder without a path", async () => {
    api.createFolder.mockResolvedValue(ok({ ...linkedRoot, sourcePath: null }));
    api.listRepos.mockResolvedValue(ok([]));

    await useWorkspaceStore.getState().createFolder("Code", null);

    expect(api.createFolder).toHaveBeenCalledWith("Code", null, null);
  });

  it("keeps a mirrored subfolder folded across a structure refresh without trying to persist it", async () => {
    const child = {
      ...linkedRoot,
      id: "linked-child",
      parentId: linkedRoot.id,
      collapsed: false,
    };
    useWorkspaceStore.setState({ folders: [linkedRoot, child] });
    api.listFolders.mockResolvedValue(ok([linkedRoot, child]));
    api.listRepos.mockResolvedValue(ok([]));

    await useWorkspaceStore.getState().setFolderCollapsed(child.id, true);
    await useWorkspaceStore.getState().refreshStructure();

    expect(useWorkspaceStore.getState().folders).toEqual([
      linkedRoot,
      { ...child, collapsed: true },
    ]);
    expect(api.setFolderCollapsed).not.toHaveBeenCalled();
  });

  it("does not reread known worktrees when a rescan leaves the sidebar unchanged", async () => {
    useWorkspaceStore.setState({
      folders: [linkedRoot],
      repos: [repoA],
      worktrees: { a: [mainA] },
    });
    api.rescanLinkedFolder.mockResolvedValue(ok(false));
    api.listFolders.mockResolvedValue(ok([linkedRoot]));
    api.listRepos.mockResolvedValue(ok([repoA]));

    const changed = await useWorkspaceStore
      .getState()
      .rescanLinkedFolder("code");

    expect(changed).toBe(false);
    expect(api.listRepos).toHaveBeenCalledOnce();
    expect(api.listWorktrees).not.toHaveBeenCalled();
  });

  it("updates a sidebar that missed a change already in the disk cache", async () => {
    useWorkspaceStore.setState({
      folders: [linkedRoot],
      repos: [repoA],
      worktrees: { a: [mainA] },
    });
    api.rescanLinkedFolder.mockResolvedValue(ok(false));
    api.listFolders.mockResolvedValue(ok([linkedRoot]));
    api.listRepos.mockResolvedValue(ok([repoA, found]));
    const newlyVisible = worktree(found.path);
    listsByRepo({ [found.id]: [newlyVisible] });

    await useWorkspaceStore.getState().rescanLinkedFolder(linkedRoot.id);

    const state = useWorkspaceStore.getState();
    expect(state.repos).toEqual([repoA, found]);
    expect(state.worktrees[found.id]).toEqual([newlyVisible]);
  });

  it("moves selection off a vanished linked project without resurrecting it from an in-flight read", async () => {
    const removed = worktree(found.path);
    useWorkspaceStore.setState({
      folders: [linkedRoot],
      repos: [repoA, found],
      worktrees: { a: [mainA], [found.id]: [removed] },
      selectedWorktreePath: removed.path,
    });
    api.rescanLinkedFolder.mockResolvedValue(ok(true));
    api.listFolders.mockResolvedValue(ok([linkedRoot]));
    api.listRepos.mockResolvedValue(ok([repoA]));
    let resolve!: (result: ReturnType<typeof ok<(typeof removed)[]>>) => void;
    api.listWorktrees.mockReturnValueOnce(
      new Promise((done) => (resolve = done)),
    );
    const lateRead = useWorkspaceStore.getState().refreshWorktrees(found.id);

    await useWorkspaceStore.getState().rescanLinkedFolder(linkedRoot.id);
    resolve(ok([removed]));
    await lateRead;

    const state = useWorkspaceStore.getState();
    expect(state.repos).toEqual([repoA]);
    expect(state.worktrees[found.id]).toBeUndefined();
    expect(state.selectedWorktreePath).toBe(mainA.path);
    expect(api.listWorktrees).toHaveBeenCalledTimes(1);
  });

  it("reloads the tree after a change and reads worktrees only for new repos", async () => {
    useWorkspaceStore.setState({
      folders: [linkedRoot],
      repos: [repoA],
      worktrees: { a: [mainA] },
    });
    api.rescanLinkedFolder.mockResolvedValue(ok(true));
    api.listFolders.mockResolvedValue(ok([linkedRoot]));
    api.listRepos.mockResolvedValue(ok([repoA, found]));
    listsByRepo({
      n: [worktree("/home/dev/code/new-repo", { isMain: true })],
    });

    const changed = await useWorkspaceStore
      .getState()
      .rescanLinkedFolder("code");

    expect(changed).toBe(true);
    expect(api.rescanLinkedFolder).toHaveBeenCalledWith("code");
    expect(useWorkspaceStore.getState().repos).toEqual([repoA, found]);
    expect(api.listWorktrees).toHaveBeenCalledTimes(1);
    expect(api.listWorktrees).toHaveBeenCalledWith("n");
  });

  it("unlinks and reloads, so the folders and projects read as ordinary ones", async () => {
    useWorkspaceStore.setState({ folders: [linkedRoot], repos: [found] });
    api.unlinkFolder.mockResolvedValue(ok(null));
    const ordinary = {
      ...linkedRoot,
      sourcePath: null,
      linkedRootId: null,
    };
    api.listFolders.mockResolvedValue(ok([ordinary]));
    api.listRepos.mockResolvedValue(ok([{ ...found, linkedRootId: null }]));

    await useWorkspaceStore.getState().unlinkFolder("code");

    expect(api.unlinkFolder).toHaveBeenCalledWith("code");
    expect(useWorkspaceStore.getState().folders).toEqual([ordinary]);
  });

  it("reads many repos' worktrees with a bounded number at once", async () => {
    const repos = Array.from({ length: 20 }, (_, index) => ({
      ...repoA,
      id: `r${index}`,
      name: `r${index}`,
      path: `/work/r${index}`,
    }));
    api.listRepos.mockResolvedValue(ok(repos));
    let running = 0;
    let peak = 0;
    api.listWorktrees.mockImplementation(async () => {
      running++;
      peak = Math.max(peak, running);
      await new Promise((resolve) => setTimeout(resolve, 0));
      running--;
      return ok([]);
    });

    await useWorkspaceStore.getState().load();

    expect(api.listWorktrees).toHaveBeenCalledTimes(20);
    expect(peak).toBeLessThanOrEqual(6);
  });
});

describe("workspaces", () => {
  const folder = (id: string, parentId: string | null = null) => ({
    id,
    name: id,
    parentId,
    collapsed: false,
    sourcePath: null,
    linkedRootId: null,
    missing: false,
  });
  const scopes = [
    folder("WORK"),
    folder("Client", "WORK"),
    folder("Legacy", "Client"),
    folder("PERSONAL"),
    folder("IFSP"),
  ];
  const apiRepo = { ...repoA, folderId: "Legacy" };
  const webRepo = { ...repoB, folderId: "PERSONAL" };
  const feature = worktree("/work/api-worktrees/feature", {
    branch: "feature",
  });

  it("restores old selection and remembers the last worktree per scope without reloading git", async () => {
    api.listFolders.mockResolvedValue(ok(scopes));
    api.listRepos.mockResolvedValue(ok([apiRepo, webRepo]));
    listsByRepo({ a: [mainA, feature], b: [mainB] });
    useWorkspaceStore.setState({ selectedWorktreePath: feature.path });
    const store = useWorkspaceStore.getState();
    await store.load();
    expect(useWorkspaceStore.getState().activeWorkspaceId).toBe("WORK");
    vi.clearAllMocks();
    store.switchWorkspace("PERSONAL");
    expect(useWorkspaceStore.getState().selectedWorktreePath).toBe(mainB.path);
    store.switchWorkspace("IFSP");
    expect(useWorkspaceStore.getState().selectedWorktreePath).toBeNull();
    store.switchWorkspace("WORK");
    expect(useWorkspaceStore.getState().selectedWorktreePath).toBe(
      feature.path,
    );
    expect(api.listWorktrees).not.toHaveBeenCalled();
    expect(api.listRepos).not.toHaveBeenCalled();
  });

  it("follows a moved worktree by path without clearing its cached worktrees", async () => {
    api.listFolders.mockResolvedValue(ok(scopes));
    api.listRepos.mockResolvedValue(ok([apiRepo, webRepo]));
    listsByRepo({ a: [mainA, feature], b: [mainB] });
    useWorkspaceStore.setState({ selectedWorktreePath: feature.path });
    const store = useWorkspaceStore.getState();
    await store.load();

    api.listRepos.mockResolvedValue(
      ok([{ ...apiRepo, folderId: "PERSONAL" }, webRepo]),
    );
    api.moveRepo.mockResolvedValue(ok(null));
    await store.moveRepo("a", "PERSONAL");
    expect(useWorkspaceStore.getState()).toMatchObject({
      activeWorkspaceId: "PERSONAL",
      selectedWorktreePath: feature.path,
      worktrees: { a: [mainA, feature] },
    });
  });

  it("keeps the selected worktree and switches to No workspace when its project leaves Work", async () => {
    api.listFolders.mockResolvedValue(ok(scopes));
    api.listRepos.mockResolvedValue(ok([apiRepo, webRepo]));
    listsByRepo({ a: [mainA, feature], b: [mainB] });
    useWorkspaceStore.setState({ selectedWorktreePath: feature.path });
    const store = useWorkspaceStore.getState();
    await store.load();
    expect(useWorkspaceStore.getState().activeWorkspaceId).toBe("WORK");

    api.listRepos.mockResolvedValue(
      ok([{ ...apiRepo, folderId: null }, webRepo]),
    );
    api.moveRepo.mockResolvedValue(ok(null));
    await store.moveRepo("a", null);

    expect(useWorkspaceStore.getState()).toMatchObject({
      activeWorkspaceId: null,
      selectedWorktreePath: feature.path,
    });
  });

  it("adds the project to the explicitly targeted group", async () => {
    useWorkspaceStore.setState({ folders: scopes, activeWorkspaceId: "WORK" });
    api.addRepo.mockResolvedValue(ok(apiRepo));
    listsByRepo({ a: [mainA] });
    await useWorkspaceStore.getState().addRepo(apiRepo.path, "Client");
    expect(api.addRepo).toHaveBeenCalledWith(apiRepo.path, "Client");
    expect(useWorkspaceStore.getState().activeWorkspaceId).toBe("WORK");
  });
});
