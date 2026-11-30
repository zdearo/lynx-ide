import { describe, expect, it } from "vitest";

import { pushApart, PUSH_GAP } from "@/team/team-push";
import {
  noteEdgesOf,
  noteNameOf,
  noteNodeId,
  noteSlotAt,
  notePortsOf,
  slotsOf,
  topRowLefts,
  topRowOrder,
  type NoteSlot,
} from "@/team/team-note-placement";

// Two members side by side on the top row, a card and its gap apart.
const cards = new Map([
  ["a", { x: 0, width: 222 }],
  ["b", { x: 256, width: 222 }],
]);

describe("topRowOrder", () => {
  it("keeps the notes with no place after the members, in their order", () => {
    expect(topRowOrder(["a", "b"], ["n1", "n2"], [])).toEqual([
      "a",
      "b",
      "n1",
      "n2",
    ]);
  });

  it("puts a note after the member it follows, and a note with no member first", () => {
    const slots: NoteSlot[] = [
      { note: "n1", after: "a" },
      { note: "n2", after: null },
    ];
    expect(topRowOrder(["a", "b"], ["n1", "n2"], slots)).toEqual([
      "n2",
      "a",
      "n1",
      "b",
    ]);
  });

  it("sends a note whose member left the row to the end", () => {
    const slots: NoteSlot[] = [{ note: "n1", after: "gone" }];
    expect(topRowOrder(["a", "b"], ["n1"], slots)).toEqual(["a", "b", "n1"]);
  });
});

describe("slotsOf", () => {
  it("reads the place of each note from the row", () => {
    expect(slotsOf(["n2", "a", "n1", "b"], new Set(["n1", "n2"]))).toEqual([
      { note: "n2", after: null },
      { note: "n1", after: "a" },
    ]);
  });
});

describe("topRowLefts", () => {
  it("packs a note after its member with the grid gap, and pushes the next member right", () => {
    const lefts = topRowLefts(cards, ["n1"], [{ note: "n1", after: "a" }]);
    expect(lefts.get("a")).toBe(0);
    expect(lefts.get("n1")).toBe(256);
    expect(lefts.get("b")).toBe(512);
  });

  it("stacks notes that share a place, each one gap after the last", () => {
    const lefts = topRowLefts(
      cards,
      ["n1", "n2"],
      [
        { note: "n1", after: "a" },
        { note: "n2", after: "a" },
      ],
    );
    expect(lefts.get("n1")).toBe(256);
    expect(lefts.get("n2")).toBe(512);
    expect(lefts.get("b")).toBe(768);
  });

  it("leaves the members where the layout put them when there are no notes", () => {
    const lefts = topRowLefts(cards, [], []);
    expect(lefts.get("a")).toBe(0);
    expect(lefts.get("b")).toBe(256);
  });
});

describe("noteSlotAt", () => {
  it("takes the first place when dragged far left, and the last when far right", () => {
    expect(noteSlotAt(cards, ["n1"], [], "n1", -5000)).toEqual([
      { note: "n1", after: null },
    ]);
    expect(noteSlotAt(cards, ["n1"], [], "n1", 5000)).toEqual([
      { note: "n1", after: "b" },
    ]);
  });

  it("takes the place between two members that is nearest to where it is held", () => {
    expect(noteSlotAt(cards, ["n1"], [], "n1", 300)).toEqual([
      { note: "n1", after: "a" },
    ]);
  });

  it("returns the same slots when the place does not change", () => {
    const slots: NoteSlot[] = [{ note: "n1", after: "b" }];
    expect(noteSlotAt(cards, ["n1"], slots, "n1", 5000)).toBe(slots);
  });
});

describe("notePortsOf", () => {
  it("leaves the note from the side facing its member, and reaches the member on that side", () => {
    expect(notePortsOf(100, 300)).toEqual({ note: "right", member: "left" });
    expect(notePortsOf(300, 100)).toEqual({ note: "left", member: "right" });
  });
});

describe("notes on the top row", () => {
  it("pushes a card aside when a note is dropped over it, and keeps the note on the row", () => {
    const placed = pushApart([
      { id: "card", corner: { x: 0, y: 0 }, size: { width: 222, height: 118 } },
      {
        id: "note:a",
        corner: { x: 100, y: 0 },
        size: { width: 222, height: 96 },
      },
    ]);
    const note = placed.get("note:a")!;
    expect(note.y).toBe(0);
    // The row is centred on where it was, so the pair keeps the gap between them.
    expect(note.x - placed.get("card")!.x).toBe(222 + PUSH_GAP);
  });

  it("moves the rows under an expanded note down, and the rows come back when it collapses", () => {
    const below = {
      id: "card",
      corner: { x: 0, y: 177 },
      size: { width: 222, height: 118 },
    };
    const expanded = pushApart([
      {
        id: "note:a",
        corner: { x: 0, y: 0 },
        size: { width: 222, height: 288 },
      },
      below,
    ]);
    expect(expanded.get("card")!.y).toBe(288 + PUSH_GAP);
    const collapsed = pushApart([
      {
        id: "note:a",
        corner: { x: 0, y: 0 },
        size: { width: 222, height: 96 },
      },
      below,
    ]);
    expect(collapsed.get("card")!.y).toBe(177);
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
