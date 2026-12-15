import { describe, expect, it } from "vitest";

import type { Folder, Repo } from "@/bindings";
import { worktree } from "@/test-support";
import {
  filterScopeForWindow,
  filterWorktreesForWindow,
  ownerOfBot,
  ownerOfClaim,
  ownerOfWorktree,
  ownerOfRepo,
  ownerOfTerminal,
  ownerOfWorkspace,
  windowAllowsTerminal,
  windowAllowsWorktree,
  windowContentFilter,
} from "@/windows/window-ownership";
import { filterIsUnrestricted } from "@/windows/window-ownership";
import type { WindowInfo } from "@/windows/window-types";
import { projectScopes } from "@/workspace/projects/project-scopes";

const folder = (id: string, name: string): Folder => ({
  id,
  name,
  parentId: null,
  collapsed: false,
  sourcePath: null,
  linkedRootId: null,
  missing: false,
});

const repo = (id: string, folderId: string | null, path: string): Repo => ({
  id,
  name: id,
  path,
  folderId,
  linkedRootId: null,
  missing: false,
});

const folders = [folder("ws1", "Workspace 1"), folder("ws2", "Workspace 2")];
const repos = [
  repo("p1", "ws1", "/p1"),
  repo("p2", "ws2", "/p2"),
  repo("p3", null, "/p3"),
];
const worktrees = {
  p1: [worktree("/p1", { isMain: true })],
  p2: [
    worktree("/p2", { isMain: true }),
    worktree("/p2/feature", { branch: "feature" }),
  ],
  p3: [worktree("/p3", { isMain: true })],
};
const context = { repos, folders, worktrees };

const windows: WindowInfo[] = [
  { label: "main", number: 1, claims: [] },
  {
    label: "work-1",
    number: 2,
    claims: [{ kind: "workspace", id: "ws1" }],
  },
  {
    label: "work-2",
    number: 3,
    claims: [
      { kind: "project", id: "p2" },
      { kind: "terminal", id: "sess-1" },
      { kind: "bot", id: "bot-1" },
    ],
  },
  {
    label: "work-3",
    number: 4,
    claims: [{ kind: "worktree", id: "/p2/feature" }],
  },
];

describe("ownership", () => {
  it("falls back to main for any unclaimed item", () => {
    expect(ownerOfClaim(windows, { kind: "worktree", id: "/p3" })).toBe("main");
    expect(ownerOfClaim(windows, { kind: "terminal", id: "gone" })).toBe(
      "main",
    );
    expect(ownerOfBot(windows, "unknown")).toBe("main");
  });

  it("follows the hierarchy workspace > project > worktree", () => {
    expect(ownerOfWorkspace(windows, "ws1")).toBe("work-1");
    expect(ownerOfWorkspace(windows, "ws2")).toBe("main");
    expect(ownerOfRepo(windows, context, "p1")).toBe("work-1");
    expect(ownerOfRepo(windows, context, "p2")).toBe("work-2");
    expect(ownerOfRepo(windows, context, "p3")).toBe("main");
    expect(ownerOfWorktree(windows, context, "/p1")).toBe("work-1");
    expect(ownerOfWorktree(windows, context, "/p2")).toBe("work-2");
    expect(ownerOfWorktree(windows, context, "/p2/feature")).toBe("work-3");
    expect(ownerOfWorktree(windows, context, "/p3")).toBe("main");
  });

  it("puts a detached terminal on its exact window, then its worktree", () => {
    expect(
      ownerOfTerminal(windows, context, {
        id: "sess-1",
        worktreePath: "/p3",
      }),
    ).toBe("work-2");
    expect(
      ownerOfTerminal(windows, context, {
        id: "sess-2",
        worktreePath: "/p2/feature",
      }),
    ).toBe("work-3");
    expect(
      ownerOfTerminal(windows, context, {
        id: "sess-3",
        worktreePath: "/p1",
      }),
    ).toBe("work-1");
  });

  it("answers whether a window owns a worktree or terminal", () => {
    expect(windowAllowsWorktree(windows, "work-1", context, "/p1")).toBe(true);
    expect(windowAllowsWorktree(windows, "main", context, "/p1")).toBe(false);
    expect(windowAllowsWorktree(windows, "work-2", context, "/p2")).toBe(true);
    expect(
      windowAllowsWorktree(windows, "work-3", context, "/p2/feature"),
    ).toBe(true);
    expect(
      windowAllowsTerminal(windows, "work-2", context, {
        id: "sess-1",
        worktreePath: "/p3",
      }),
    ).toBe(true);
  });
});

describe("window content filtering", () => {
  it("does not restrict the main window", () => {
    const filter = windowContentFilter(windows, "main");
    expect(filterIsUnrestricted(filter)).toBe(true);
    const index = projectScopes(folders, repos);
    expect(
      filterScopeForWindow(index.byId.get("ws1")!, worktrees, filter),
    ).not.toBeNull();
    expect(
      filterWorktreesForWindow(index.byId.get("ws2")!, worktrees, filter),
    ).toBe(worktrees);
  });

  it("shows a secondary window only its claimed workspace", () => {
    const filter = windowContentFilter(windows, "work-1");
    const index = projectScopes(folders, repos);
    const ws1 = filterScopeForWindow(index.byId.get("ws1")!, worktrees, filter);
    expect(ws1?.repos.map((item) => item.id)).toEqual(["p1"]);
    expect(
      filterScopeForWindow(index.byId.get("ws2")!, worktrees, filter),
    ).toBeNull();
    expect(
      filterScopeForWindow(index.byId.get(null)!, worktrees, filter),
    ).toBeNull();
  });

  it("shows one worktree of a project claimed elsewhere without showing the rest", () => {
    const filter = windowContentFilter(windows, "work-3");
    const index = projectScopes(folders, repos);
    const ws2 = filterScopeForWindow(index.byId.get("ws2")!, worktrees, filter);
    expect(ws2?.repos.map((item) => item.id)).toEqual(["p2"]);
    expect(
      filterWorktreesForWindow(
        index.byId.get("ws2")!,
        worktrees,
        filter,
      ).p2.map((entry) => entry.path),
    ).toEqual(["/p2/feature"]);
  });

  it("keeps all worktrees of a claimed project", () => {
    const filter = windowContentFilter(windows, "work-2");
    const index = projectScopes(folders, repos);
    expect(
      filterWorktreesForWindow(
        index.byId.get("ws2")!,
        worktrees,
        filter,
      ).p2.map((entry) => entry.path),
    ).toEqual(["/p2", "/p2/feature"]);
  });
});
