import { beforeEach, describe, expect, it, vi } from "vitest";

import { commands, type ChangedFile } from "@/bindings";
import { changeOf, useChangesStore } from "@/changes/changes-store";
import { failure, ok } from "@/test-support";

vi.mock("@/bindings", () => ({ commands: { refreshChanges: vi.fn() } }));

const api = vi.mocked(commands);
const initialState = useChangesStore.getState();
const wt = "/work/api";

const modified = (path: string): ChangedFile => ({
  path,
  originalPath: null,
  stagedLines: null,
  unstagedLines: null,
  staged: null,
  unstaged: "modified",
});

const version = (number: number, files: ChangedFile[]) => ({
  worktreePath: wt,
  version: number,
  files,
  git: false,
});

beforeEach(() => {
  vi.resetAllMocks();
  useChangesStore.setState(initialState, true);
});

describe("receive", () => {
  it("stores the files and the version the backend sent", () => {
    useChangesStore.getState().receive(version(1, [modified("a.ts")]));

    const changes = useChangesStore.getState().byWorktree[wt];
    expect(changes).toMatchObject({ status: "ready", version: 1 });
    expect(changeOf(changes, "a.ts")).toBeDefined();
    expect(changeOf(changes, "b.ts")).toBeUndefined();
  });

  it("ignores a version that is not newer than the one held", () => {
    const { receive } = useChangesStore.getState();
    receive(version(2, [modified("a.ts")]));

    receive(version(1, [modified("b.ts")]));

    const changes = useChangesStore.getState().byWorktree[wt];
    expect(changes.version).toBe(2);
    expect(changeOf(changes, "b.ts")).toBeUndefined();
  });

  it("keeps the same list object when a new version has the same files", () => {
    const { receive } = useChangesStore.getState();
    receive(version(1, [modified("a.ts")]));
    const first = useChangesStore.getState().byWorktree[wt].files;

    receive(version(2, [modified("a.ts")]));

    const second = useChangesStore.getState().byWorktree[wt];
    expect(second.files).toBe(first);
    expect(second.version).toBe(2);
  });
});

describe("refresh", () => {
  it("asks the backend to read the changes again", async () => {
    api.refreshChanges.mockResolvedValue(ok(null));

    await useChangesStore.getState().refresh(wt);

    expect(api.refreshChanges).toHaveBeenCalledWith(wt);
  });

  it("keeps the last list when the read fails", async () => {
    useChangesStore.getState().receive(version(1, [modified("a.ts")]));
    api.refreshChanges.mockResolvedValue(failure("git", "boom"));

    await useChangesStore.getState().refresh(wt);

    const changes = useChangesStore.getState().byWorktree[wt];
    expect(changes.files).toHaveLength(1);
    expect(changes.status).toBe("ready");
    expect(changes.error).toContain("boom");
  });

  it("reports the failure when there is no list to keep", async () => {
    api.refreshChanges.mockResolvedValue(failure("notAGitRepo", "not a repo"));

    await useChangesStore.getState().refresh(wt);

    expect(useChangesStore.getState().byWorktree[wt]).toMatchObject({
      status: "error",
    });
  });
});
