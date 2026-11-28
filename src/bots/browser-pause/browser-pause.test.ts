import { describe, expect, it } from "vitest";

import {
  canDiscard,
  mayHaveHappened,
  personChoices,
  requestFor,
  resumeChoice,
  type PauseView,
} from "@/bots/browser-pause/browser-pause";

const view = (overrides: Partial<PauseView> = {}): PauseView => ({
  stage: "paused",
  host: "example.com",
  actionsSent: 0,
  readSinceReturn: false,
  ...overrides,
});

describe("how the person may resume a bot's pause", () => {
  it("waits while the person holds the tab", () => {
    expect(resumeChoice(view({ stage: "paused" }))).toBe("none");
  });

  it("needs a fresh read after the tab is handed back, then resumes on the same tab", () => {
    expect(resumeChoice(view({ stage: "returned" }))).toBe("readFirst");
    expect(
      resumeChoice(view({ stage: "returned", readSinceReturn: true })),
    ).toBe("resume");
  });

  it("asks for a new tab when the old one is gone or the engine started again", () => {
    expect(resumeChoice(view({ stage: "tabClosed" }))).toBe("newTab");
    expect(resumeChoice(view({ stage: "restarted" }))).toBe("newTab");
  });

  it("offers nothing once the pause is resumed or discarded, or the control is lost", () => {
    for (const stage of ["resumed", "discarded", "controlLost"] as const) {
      expect(resumeChoice(view({ stage })), stage).toBe("none");
    }
  });
});

describe("discarding and the actions the bot sent", () => {
  it("can be discarded until it is over", () => {
    expect(canDiscard(view({ stage: "returned" }))).toBe(true);
    expect(canDiscard(view({ stage: "resumed" }))).toBe(false);
    expect(canDiscard(view({ stage: "discarded" }))).toBe(false);
  });

  it("says an action may have happened once the bot sent some and the pause is past the hold", () => {
    expect(mayHaveHappened(view({ stage: "paused", actionsSent: 2 }))).toBe(
      false,
    );
    expect(mayHaveHappened(view({ stage: "returned", actionsSent: 2 }))).toBe(
      true,
    );
    expect(mayHaveHappened(view({ stage: "returned", actionsSent: 0 }))).toBe(
      false,
    );
  });
});

describe("the person's choices on a pause", () => {
  it("offers resume once the tab is read, a new tab after it is gone, and discard until it is over", () => {
    expect(
      personChoices(view({ stage: "returned", readSinceReturn: true })),
    ).toEqual(["resume", "discard"]);
    expect(personChoices(view({ stage: "tabClosed" }))).toEqual([
      "linkNewTab",
      "discard",
    ]);
    expect(personChoices(view({ stage: "resumed" }))).toEqual([]);
    expect(personChoices(view({ stage: "paused" }))).toEqual(["discard"]);
  });
});

describe("the request a choice sends", () => {
  it("names the new tab only for linking one, and sends nothing without it", () => {
    expect(requestFor("resume", null)).toEqual({ kind: "resume" });
    expect(requestFor("discard", null)).toEqual({ kind: "discard" });
    expect(requestFor("linkNewTab", 7)).toEqual({
      kind: "linkNewTab",
      page: 7,
    });
    expect(requestFor("linkNewTab", null)).toBeNull();
  });
});
