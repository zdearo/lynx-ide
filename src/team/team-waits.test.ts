import { describe, expect, it } from "vitest";

import { waitEdgesOf } from "@/team/team-waits";

describe("waitEdgesOf", () => {
  const members = [
    { id: "a", worktree: "/repo", dependsOn: [] },
    { id: "b", worktree: "/repo", dependsOn: ["a"] },
    { id: "c", worktree: "/repo", dependsOn: ["a", "b"] },
    { id: "x", worktree: "/outro", dependsOn: ["a"] },
  ];

  it("draws an arrow from each task a step waits for to that step", () => {
    const drawn = new Set(["a", "b", "c", "x"]);
    const edges = waitEdgesOf(members, (id) => drawn.has(id));

    expect(edges.map((edge) => [edge.from, edge.to])).toEqual([
      ["a", "b"],
      ["a", "c"],
      ["b", "c"],
    ]);
  });

  it("draws nothing for a task that is not on the map, or across worktrees", () => {
    const drawn = new Set(["a", "c"]);
    const edges = waitEdgesOf(members, (id) => drawn.has(id));

    expect(edges.map((edge) => edge.id)).toEqual(["wait:a->c"]);
  });
});
