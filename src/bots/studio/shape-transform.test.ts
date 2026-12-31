import { validateAvatar } from "open-bot-avatar";
import { describe, expect, it } from "vitest";

import { FACE_SHAPES } from "@/bots/bot-face";
import { stretchShape } from "@/bots/studio/shape-transform";

describe("stretchShape", () => {
  it("keeps every built-in shape valid when nothing changes", () => {
    for (const shape of FACE_SHAPES) {
      expect(validateAvatar(shape).ok, shape.id).toBe(true);
      expect(validateAvatar(stretchShape(shape, 1, 1)).ok, shape.id).toBe(true);
    }
  });

  it("mirrors twice back to the same drawing and stays valid mirrored", () => {
    for (const shape of FACE_SHAPES) {
      const once = stretchShape(shape, -1, 1);
      expect(validateAvatar(once).ok, shape.id).toBe(true);
      expect(stretchShape(once, -1, 1).body.path).toBe(
        stretchShape(shape, 1, 1).body.path,
      );
    }
  });

  it("stretches arcs and relative commands", () => {
    const ring = {
      ...FACE_SHAPES[0]!,
      body: { path: "M20 50a30 30 0 1 1 60 0a30 30 0 1 1-60 0z" },
    };
    expect(stretchShape(ring, 1, 0.5).body.path).toBe(
      "M20 50A30 15 0 1 1 80 50A30 15 0 1 1 20 50Z",
    );
  });
});
