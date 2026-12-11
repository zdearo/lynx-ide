import { describe, expect, it } from "vitest";

import { createHomeSession, homeFileKey } from "./bot-home-session";

describe("bot home files", () => {
  const memory = { kind: "memory" } as const;
  const topic = { kind: "topic", name: "release" } as const;
  const original = { revision: "t1", text: "Original" };

  it("keeps unsaved text and the matching revision across navigation and opening the same bot again", () => {
    const home = createHomeSession();
    home.select("bot-one", memory);
    home.write("bot-one", memory, { base: original, text: "Not saved" });
    home.select("bot-one", topic);
    expect(home.location("bot-one")).toEqual(topic);
    expect(home.draft("bot-one", memory)).toEqual({
      base: original,
      text: "Not saved",
    });
    expect(home.draft("bot-one", topic)).toBeUndefined();
    home.select("bot-one", null);
    expect(home.location("bot-one")).toBeUndefined();
    expect(home.draft("bot-one", memory)?.base.revision).toBe("t1");
  });

  it("does not share a draft between bots or keep a saved edit as a draft", () => {
    const home = createHomeSession();
    home.write("bot-one", memory, { base: original, text: "Edited" });
    expect(home.draft("bot-two", memory)).toBeUndefined();
    home.write("bot-one", memory, { base: original, text: original.text });
    expect(home.draft("bot-one", memory)).toBeUndefined();
  });

  it("keys report revisions separately from one another and from editable topics", () => {
    const report = { kind: "report", name: "release", version: 1 } as const;
    expect(homeFileKey(report)).not.toBe(
      homeFileKey({ ...report, version: 2 }),
    );
    expect(homeFileKey(report)).not.toBe(homeFileKey(topic));
  });
});
