import { describe, expect, it } from "vitest";

import {
  noteEdgesOf,
  noteNameOf,
  noteNodeId,
  placeNotes,
} from "@/team/team-note-placement";

describe("placeNotes", () => {
  it("starts after the rightmost visible card and accounts for an expanded note", () => {
    const cards = [
      { corner: { x: 0, y: 100 }, size: { width: 264, height: 124 } },
      { corner: { x: 400, y: 80 }, size: { width: 480, height: 300 } },
    ];
    expect([
      ...placeNotes(cards, [
        { id: "note:a", height: 330 },
        { id: "note:b", height: 96 },
      ]),
    ]).toEqual([
      ["note:a", { x: 920, y: 80 }],
      ["note:b", { x: 920, y: 450 }],
    ]);
  });

  it("starts at the origin when there are no members", () => {
    expect(
      placeNotes([], [{ id: "note:a", height: 96 }]).get("note:a"),
    ).toEqual({ x: 0, y: 0 });
  });
});

describe("noteNameOf", () => {
  it("identifies notes without treating members as notes", () => {
    expect(noteNameOf(noteNodeId("plano"))).toBe("plano");
    expect(noteNameOf("3f2a9c1e-7b4d-4e8a-9c0f-1a2b3c4d5e6f")).toBeNull();
  });
});

describe("noteEdgesOf", () => {
  const links = [
    { worktree: "/repo", note: "plano", memberId: "writer" },
    { worktree: "/repo", note: "plano", memberId: "reviewer" },
    { worktree: "/outro", note: "plano", memberId: "docs" },
    { worktree: "/repo", note: "fora", memberId: "writer" },
  ];
  const drawn = new Set([noteNodeId("plano"), "writer", "docs"]);

  it("joins a note to each member of its worktree that is drawn, and nothing else", () => {
    const edges = noteEdgesOf(links, "/repo", (id) => drawn.has(id));

    expect(edges).toEqual([
      {
        id: "note:plano->writer",
        source: "note:plano",
        target: "writer",
      },
    ]);
  });
});
