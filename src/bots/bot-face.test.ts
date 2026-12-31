import { describe, expect, it } from "vitest";

import {
  ASLEEP_AFTER_MS,
  botSituation,
  EMPTY_LIBRARY,
  faceLook,
  FACE_SHAPES,
  needsRim,
  NEUTRAL_MOOD,
  readMood,
  momentOf,
  readShape,
  SITUATION_LOOK,
  workerSituation,
} from "./bot-face";

const BOX = {
  version: 1,
  id: "box",
  name: "Box",
  body: { path: "M20 20 H80 V80 H20 Z" },
  eyes: { x: 50, y: 46, spacing: 15, scale: 1 },
};

describe("faceLook", () => {
  it("reads what the face carries when this computer lacks it", () => {
    const face = {
      shape: "custom:box",
      color: "custom:lime",
      mood: "custom:nap",
      eyes: null,
      kept: {
        shape: JSON.stringify(BOX),
        color: '{"version":1,"id":"lime","name":"Lime","hex":"#A0E020"}',
        mood: JSON.stringify({ ...NEUTRAL_MOOD, id: "nap", name: "Nap" }),
      },
    };
    const look = faceLook("ada", "sky", face);
    expect(look).toMatchObject({ shape: "custom:box", color: "#a0e020" });
    expect(look.spec?.name).toBe("Nap");
    // Carried text is untrusted like a file: a number out of bounds drops the mood.
    expect(
      readMood(JSON.stringify({ ...NEUTRAL_MOOD, name: "x", tilt: 90 })),
    ).toBeNull();
    expect(
      faceLook("ada", "sky", { ...face, mood: "custom:other" }).spec,
    ).toBeNull();
  });

  it("rims a body the surfaces would swallow", () => {
    expect([needsRim("#2b2b30"), needsRim("#e9e1cf")]).toEqual([true, true]);
    expect([needsRim("#3686c4"), needsRim("#000000")]).toEqual([false, true]);
  });

  it("keeps the saved colour, and ignores what it does not know", () => {
    const plain = faceLook("ada", "sky");
    expect(plain).toMatchObject({ color: "#3686c4", mood: "neutral" });
    expect(
      faceLook("ada", "sky", {
        shape: "fantome",
        color: "rouge",
        mood: "triste",
        eyes: "x",
      }),
    ).toEqual(plain);
  });

  it("wears what was picked, a shape of the library while it exists", () => {
    const box = readShape(JSON.stringify(BOX));
    if (!box.ok) throw new Error(box.errors.join());
    const face = {
      shape: "custom:box",
      color: "ink",
      mood: "happy",
      eyes: null,
    };
    const library = { ...EMPTY_LIBRARY, shapes: { box: box.value } };
    expect(faceLook("ada", "sky", face, library)).toMatchObject({
      shape: "custom:box",
      definition: box.value,
      mood: "happy",
      eyesId: "light",
      rim: true,
    });
    expect(faceLook("ada", "sky", face).definition).toBe(
      faceLook("ada", "sky").definition,
    );
  });
});

describe("readShape", () => {
  it("takes the JSON out of an answer and nothing outside the contract", () => {
    expect(
      readShape(`Here:\n\`\`\`json\n${JSON.stringify(BOX)}\n\`\`\``).ok,
    ).toBe(true);
    expect(readShape("<svg onload=x/>").ok).toBe(false);
    expect(readShape("{").ok).toBe(false);
    expect(readShape(JSON.stringify({ ...BOX, svg: "<svg/>" })).ok).toBe(false);
    expect(readShape(`{"a":"${"x".repeat(9000)}"}`).ok).toBe(false);
  });

  it("accepts every built-in shape", () => {
    for (const shape of FACE_SHAPES)
      expect(readShape(JSON.stringify(shape)).ok).toBe(true);
  });
});

describe("botSituation", () => {
  it("puts the status first, then unread, then how long it has been quiet", () => {
    expect(botSituation({ status: "needsYou", unseen: true })).toBe("needsYou");
    expect(botSituation({ status: "working", tool: true })).toBe("tool");
    expect(botSituation({ status: "working" })).toBe("thinking");
    expect(botSituation({ status: "ready", unseen: true })).toBe("unseen");
    expect(botSituation({ status: "ready", quietFor: ASLEEP_AFTER_MS })).toBe(
      "asleep",
    );
    expect(botSituation({ status: "ready" })).toBe("ready");
  });

  it("only animates what has something going on", () => {
    const moving = Object.entries(SITUATION_LOOK)
      .filter(([, look]) => look.animate)
      .map(([situation]) => situation);
    expect(moving).toEqual(["needsYou", "tool", "thinking", "waiting"]);
  });

  it("maps a worker and plays a moment between rest and work", () => {
    expect(workerSituation("working")).toBe("thinking");
    expect(workerSituation("done")).toBe("ready");
    expect(momentOf("ready", "thinking")).toBe("wink");
    expect(momentOf("thinking", "tool")).toBeNull();
    expect(momentOf("tool", "failed")).toBeNull();
    expect(momentOf("thinking", "unseen")).toBe("celebrate");
  });
});
