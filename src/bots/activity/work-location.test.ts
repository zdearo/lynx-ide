import { describe, expect, it } from "vitest";

import type { Repo, WorktreeInfo } from "@/bindings";
import { describeWorkLocation, workLocationIndex } from "./work-location";

function tree(
  path: string,
  destination?: WorktreeInfo["destination"],
): WorktreeInfo {
  return {
    path,
    name: "feature",
    branch: "main",
    head: null,
    baseRef: null,
    isMain: false,
    locked: false,
    prunable: false,
    destination,
  };
}
const repo: Repo = {
  id: "p",
  name: "Docs",
  path: "/docs",
  folderId: null,
  linkedRootId: null,
  missing: false,
};

describe("bot work placement", () => {
  it("labels identically named local and SSH worktrees by exact workspace identity", () => {
    const locations = workLocationIndex([repo], {
      p: [
        tree("/docs/feature"),
        tree("lynx-ssh://docs", {
          hostId: "debian",
          label: "Debian dev box",
          path: "/docs/feature",
        }),
        { ...tree("/gone"), prunable: true },
      ],
    });
    expect(describeWorkLocation(locations.get("/docs/feature"))).toBe(
      "Docs · main · This computer",
    );
    expect(describeWorkLocation(locations.get("lynx-ssh://docs"))).toBe(
      "Docs · main · Debian dev box",
    );
    expect(describeWorkLocation(locations.get("/gone"))).toBe(
      "Checkout unavailable",
    );
  });
});
