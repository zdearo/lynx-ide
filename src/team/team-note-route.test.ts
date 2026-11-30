import { describe, expect, it } from "vitest";

import { routeNoteLink } from "@/team/team-note-route";

describe("note link routing", () => {
  const note = { x1: 520, x2: 742, y1: 0, y2: 160 };
  const terminal = { x1: 0, x2: 486, y1: 0, y2: 300 };
  const child = { x1: 130, x2: 352, y1: 324, y2: 442 };

  it("uses the free lane under a terminal that blocks the link", () => {
    expect(routeNoteLink(note, child, [terminal])).toEqual([
      { x: 520, y: 80 },
      { x: 510, y: 80 },
      { x: 510, y: 383 },
      { x: 352, y: 383 },
    ]);
  });

  it("keeps a clear link between aligned cards straight", () => {
    const beside = { x1: 800, x2: 1022, y1: 0, y2: 160 };
    expect(routeNoteLink(note, beside, [])).toEqual([
      { x: 742, y: 80 },
      { x: 800, y: 80 },
    ]);
  });

  it("leaves and reaches facing ports with the note on the left", () => {
    const destination = { x1: 800, x2: 1022, y1: 200, y2: 320 };
    expect(routeNoteLink(note, destination, [])).toEqual([
      { x: 742, y: 80 },
      { x: 790, y: 80 },
      { x: 790, y: 260 },
      { x: 800, y: 260 },
    ]);
  });

  it("returns no visible route while the dragged note's port is covered", () => {
    const held = { x1: 410, x2: 632, y1: 0, y2: 160 };
    expect(routeNoteLink(held, child, [terminal])).toBeNull();
  });
});
