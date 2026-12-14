import { beforeEach, describe, expect, it, vi } from "vitest";

import { commands } from "@/bindings";
import { ok, worktree } from "@/test-support";
import { useWorkspaceStore } from "@/workspace/workspace-store";
import {
  resetWindowStoreForTests,
  useWindowStore,
} from "@/windows/window-store";

vi.mock("@/bindings", () => ({
  commands: {
    listRepos: vi.fn(),
    listFolders: vi.fn(),
    listWorktrees: vi.fn(),
    removeRepo: vi.fn(),
  },
  events: {
    lynxWindowsChanged: { listen: vi.fn().mockResolvedValue(() => {}) },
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
const mainA = worktree("/work/api", { isMain: true, branch: "main" });
const featureA = worktree("/work/api-feature", { branch: "feature" });

const windowsWith = (
  claims: { kind: "worktree" | "project" | "terminal"; id: string }[],
) => [
  { label: "main", number: 1, claims: [] },
  { label: "work-1", number: 2, claims },
];

beforeEach(() => {
  vi.resetAllMocks();
  resetWindowStoreForTests();
  useWorkspaceStore.setState(initialState, true);
  api.listFolders.mockResolvedValue(ok([]));
  api.listRepos.mockResolvedValue(ok([repoA]));
  api.listWorktrees.mockResolvedValue(ok([mainA, featureA]));
});

async function claimAs(label: string, windows: ReturnType<typeof windowsWith>) {
  useWindowStore
    .getState()
    .applySnapshot({ label, windows }, { adoptLabel: true });
}

describe("window scope selection", () => {
  it("selects only the claimed worktree in a secondary window", async () => {
    await claimAs(
      "work-1",
      windowsWith([{ kind: "worktree", id: featureA.path }]),
    );

    await useWorkspaceStore.getState().load();

    expect(useWorkspaceStore.getState().selectedWorktreePath).toBe(
      featureA.path,
    );
  });

  it("keeps the main window off worktrees owned by another window", async () => {
    await claimAs("main", windowsWith([{ kind: "worktree", id: mainA.path }]));

    await useWorkspaceStore.getState().load();

    expect(useWorkspaceStore.getState().selectedWorktreePath).toBe(
      featureA.path,
    );
  });

  it("moves the main selection when a secondary window claims it", async () => {
    await claimAs("main", [{ label: "main", number: 1, claims: [] }]);
    await useWorkspaceStore.getState().load();
    expect(useWorkspaceStore.getState().selectedWorktreePath).toBe(mainA.path);

    await claimAs("main", windowsWith([{ kind: "worktree", id: mainA.path }]));

    expect(useWorkspaceStore.getState().selectedWorktreePath).toBe(
      featureA.path,
    );
  });

  it("does not select an owned worktree from another window in main", async () => {
    await claimAs(
      "main",
      windowsWith([{ kind: "worktree", id: featureA.path }]),
    );
    await useWorkspaceStore.getState().load();

    useWorkspaceStore.getState().selectWorktree(featureA.path);

    expect(useWorkspaceStore.getState().selectedWorktreePath).toBe(mainA.path);
  });

  it("claims every worktree of a project and its workspace", async () => {
    await claimAs("work-1", windowsWith([{ kind: "project", id: "a" }]));

    await useWorkspaceStore.getState().load();

    expect(useWorkspaceStore.getState().selectedWorktreePath).toBe(mainA.path);
    useWorkspaceStore.getState().selectWorktree(featureA.path);
    expect(useWorkspaceStore.getState().selectedWorktreePath).toBe(
      featureA.path,
    );
  });
});
