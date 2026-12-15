import { describe, expect, it } from "vitest";

import type { Folder, Repo, TerminalInfo } from "@/bindings";
import { session, worktree } from "@/test-support";
import {
  keepHostedTerminals,
  resolveTerminalOwner,
  terminalOwnershipFor,
  type TerminalOwnershipSnapshot,
} from "@/terminal/terminal-window";
import type { WindowInfo } from "@/windows/window-types";

const folder = (id: string): Folder => ({
  id,
  name: id,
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

const folders = [folder("ws1"), folder("ws2")];
const repos = [repo("p1", "ws1", "/p1"), repo("p2", "ws2", "/p2")];
const worktrees = {
  p1: [worktree("/p1", { isMain: true })],
  p2: [
    worktree("/p2", { isMain: true }),
    worktree("/p2/feature", { branch: "feature" }),
  ],
};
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
    claims: [{ kind: "terminal", id: "detached" }],
  },
];

function snapshot(
  label: string,
  overrides: Partial<TerminalOwnershipSnapshot> = {},
): TerminalOwnershipSnapshot {
  return {
    label,
    windows,
    bootstrapped: true,
    workspaceLoaded: true,
    repos,
    folders,
    worktrees,
    sessions: [
      session("owned-by-workspace", "/p1"),
      session("detached", "/p2"),
      session("unclaimed", "/p2"),
    ] as TerminalInfo[],
    ...overrides,
  };
}

describe("terminal window ownership", () => {
  it("lets an exact terminal claim win over the worktree hierarchy", () => {
    expect(resolveTerminalOwner(snapshot("work-2"), "detached")).toBe("work-2");
    expect(resolveTerminalOwner(snapshot("main"), "detached")).toBe("work-2");
  });

  it("follows the worktree and workspace hierarchy when the terminal has no exact claim", () => {
    expect(resolveTerminalOwner(snapshot("work-1"), "owned-by-workspace")).toBe(
      "work-1",
    );
    expect(resolveTerminalOwner(snapshot("main"), "owned-by-workspace")).toBe(
      "work-1",
    );
    expect(resolveTerminalOwner(snapshot("main"), "unclaimed")).toBe("main");
  });

  it("waits while claims or the workspace hierarchy are not loaded", () => {
    expect(
      resolveTerminalOwner(
        snapshot("main", { bootstrapped: false }),
        "unclaimed",
      ),
    ).toBeNull();
    expect(
      resolveTerminalOwner(
        snapshot("main", { workspaceLoaded: false }),
        "unclaimed",
      ),
    ).toBeNull();
    // An exact claim does not need the workspace hierarchy.
    expect(
      resolveTerminalOwner(
        snapshot("main", { workspaceLoaded: false }),
        "detached",
      ),
    ).toBe("work-2");
    // With no scope claimed elsewhere, an unclaimed terminal resolves to main immediately.
    expect(
      resolveTerminalOwner(
        snapshot("main", {
          workspaceLoaded: false,
          windows: [{ label: "main", number: 1, claims: [] }],
        }),
        "unclaimed",
      ),
    ).toBe("main");
  });

  it("reports owned or other for the current window", () => {
    expect(
      terminalOwnershipFor(snapshot("work-1"), "owned-by-workspace"),
    ).toEqual({ status: "owned", owner: "work-1" });
    expect(
      terminalOwnershipFor(snapshot("main"), "owned-by-workspace"),
    ).toEqual({
      status: "other",
      owner: "work-1",
    });
    expect(
      terminalOwnershipFor(
        snapshot("main", { bootstrapped: false }),
        "unclaimed",
      ),
    ).toEqual({ status: "pending" });
  });

  it("keeps hosted mounts only for sessions this window owns, even hidden ones", () => {
    const kept = keepHostedTerminals(snapshot("main"), [
      "owned-by-workspace",
      "detached",
      "unclaimed",
    ]);
    expect([...kept]).toEqual(["unclaimed"]);

    const pending = keepHostedTerminals(
      snapshot("main", { workspaceLoaded: false }),
      ["unclaimed", "detached"],
    );
    expect([...pending].sort()).toEqual(["unclaimed"]);
  });
});
