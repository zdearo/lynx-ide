import { describe, expect, it } from "vitest";
import type { Folder, Repo } from "@/bindings";
import {
  projectScopes,
  scopeOwningPath,
  worktreeInScope,
} from "./project-scopes";
import { worktree } from "@/test-support";

const folder = (
  id: string,
  parentId: string | null,
  extras: Partial<Folder> = {},
): Folder => ({
  id,
  name: id,
  parentId,
  collapsed: true,
  sourcePath: null,
  linkedRootId: null,
  missing: false,
  ...extras,
});
const repo = (
  id: string,
  folderId: string | null,
  linkedRootId: string | null = null,
): Repo => ({
  id,
  name: id,
  path: "/repos/" + id,
  folderId,
  linkedRootId,
  missing: false,
});

describe("projectScopes", () => {
  it("uses existing roots as workspaces, flattens legacy and mirrored depths and retains ID/path", () => {
    const work = folder("WORK", null);
    const personal = folder("PERSONAL", null);
    const group = folder("ZDTEC", work.id);
    const old = folder("old", group.id);
    const linked = folder("source", old.id, {
      sourcePath: "/repos",
      linkedRootId: "source",
    });
    const mirror = folder("deeper", linked.id, { linkedRootId: linked.id });
    const deep = repo("a", mirror.id, linked.id);
    const direct = repo("b", work.id);
    const loose = repo("c", null);
    const folders = [work, personal, group, old, linked, mirror];
    const repos = [deep, direct, loose];
    const index = projectScopes(folders, repos);
    expect(index).toBe(projectScopes(folders, repos));
    expect(index.byId.get(work.id)).toEqual({
      workspace: work,
      linkedRoots: [linked],
      repos: [deep, direct],
      nodes: [
        {
          kind: "folder",
          folder: group,
          children: [{ kind: "repo", repo: deep }],
        },
        { kind: "repo", repo: direct },
      ],
    });
    expect(index.byId.get(null)?.repos).toEqual([loose]);
    expect(index.byRepo.get(deep.id)).toBe(work.id);
    expect(deep.folderId).toBe(mirror.id);
  });

  it("preserves scopes with no projects and skips stale or missing worktrees", () => {
    const work = folder("WORK", null);
    const other = folder("IFSP", null);
    const main = repo("a", work.id);
    const index = projectScopes([work, other], [main]);
    const wt = worktree("/repos/a");
    const missing = worktree("/repos/a/old", { prunable: true });
    const lists = { a: [wt, missing] };
    expect(scopeOwningPath(index, lists, wt.path)).toBe(work.id);
    expect(worktreeInScope(index.byId.get(work.id), lists, missing.path)).toBe(
      wt.path,
    );
    expect(worktreeInScope(index.byId.get(other.id), lists)).toBeNull();
  });
});
